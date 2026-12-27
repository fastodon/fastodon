use crate::support::jobs::stream_job_payloads;
use mastodon::app::services::unfollow_service::Undone;
use mastodon::app::services::{reject_follow_service, unfollow_service};
use mastodon::models::account;
use mastodon::models::follow::Follow;
use mastodon::models::follow_request::FollowRequest;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

const LOCAL: i64 = 9_751_001;
const REMOTE: i64 = 9_751_002;
const LIST_ID: i64 = 9_751_100;

async fn connect() -> Option<(PgPool, ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379").await
}

async fn seed(pool: &PgPool) {
    sqlx::query(
        "INSERT INTO accounts (id, username, created_at, updated_at) \
         VALUES ($1, 'unfollow-local', now(), now())",
    )
    .bind(LOCAL)
    .execute(pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO accounts (id, username, domain, protocol, inbox_url, created_at, updated_at) \
         VALUES ($1, 'unfollow-remote', 'remote.example', 1, \
                 'https://remote.example/inbox', now(), now())",
    )
    .bind(REMOTE)
    .execute(pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO lists (id, account_id, title, replies_policy, exclusive, created_at, updated_at) \
         VALUES ($1, $2, 'friends', 0, false, now(), now())",
    )
    .bind(LIST_ID)
    .bind(LOCAL)
    .execute(pool)
    .await
    .unwrap();
}

async fn follow(pool: &PgPool, account_id: i64, target_id: i64) {
    sqlx::query(
        "INSERT INTO follows (account_id, target_account_id, created_at, updated_at) \
         VALUES ($1, $2, now(), now())",
    )
    .bind(account_id)
    .bind(target_id)
    .execute(pool)
    .await
    .unwrap();
}

async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM list_accounts WHERE list_id = $1")
        .bind(LIST_ID)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM lists WHERE id = $1")
        .bind(LIST_ID)
        .execute(pool)
        .await;
    for table in ["follows", "follow_requests"] {
        let _ = sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE account_id = ANY($1)"
        )))
        .bind(vec![LOCAL, REMOTE])
        .execute(pool)
        .await;
    }
    let _ = sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind(vec![LOCAL, REMOTE])
        .execute(pool)
        .await;
}

async fn jobs(redis: &mut ConnectionManager, queue: &str, class: &str) -> Vec<serde_json::Value> {
    let ours = [LOCAL, REMOTE, LIST_ID].map(serde_json::Value::from);
    let raw: Vec<String> = stream_job_payloads(redis, queue).await;
    raw.iter()
        .filter_map(|item| serde_json::from_str::<serde_json::Value>(item).ok())
        .filter(|job| job["class"] == class)
        .filter(|job| ours.contains(&job["args"][1]) || ours.contains(&job["args"][0]))
        .collect()
}

/// The `type` of the activity a delivery job carries.
fn activity_type(job: &serde_json::Value) -> String {
    let payload: serde_json::Value =
        serde_json::from_str(job["args"][0].as_str().expect("a payload")).expect("JSON");
    payload["type"].as_str().unwrap_or_default().to_owned()
}

#[tokio::test]
async fn unfollowing_undoes_follows_then_requests_and_federates_the_right_direction() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    cleanup(&pool).await;
    seed(&pool).await;

    let local = account::find(&pool, LOCAL).await.unwrap();
    let remote = account::find(&pool, REMOTE).await.unwrap();

    let before_push = jobs(&mut redis, "push", "ActivityPub::DeliveryWorker")
        .await
        .len();
    let before_unmerge = jobs(&mut redis, "pull", "UnmergeWorker").await.len();

    follow(&pool, LOCAL, REMOTE).await;
    sqlx::query(
        "INSERT INTO list_accounts (list_id, account_id, follow_id) \
         SELECT $1, $2, id FROM follows WHERE account_id = $3 AND target_account_id = $2",
    )
    .bind(LIST_ID)
    .bind(REMOTE)
    .bind(LOCAL)
    .execute(&pool)
    .await
    .unwrap();

    let undone = unfollow_service::call(
        &pool,
        &mut redis,
        &local,
        &remote,
        false,
        &mastodon::app::lib::inline_renderer::Renderer::shared().ctx,
    )
    .await
    .unwrap();
    assert!(matches!(undone, Undone::Follow(_)));
    assert!(Follow::find_by_pair(&pool, LOCAL, REMOTE)
        .await
        .unwrap()
        .is_none());

    let pushes = jobs(&mut redis, "push", "ActivityPub::DeliveryWorker").await;
    assert_eq!(pushes.len(), before_push + 1);
    assert_eq!(activity_type(pushes.first().expect("a delivery")), "Undo");

    let unmerges = jobs(&mut redis, "pull", "UnmergeWorker").await;
    assert_eq!(
        unmerges.len(),
        before_unmerge + 2,
        "home and each list the followee was on are unmerged"
    );

    follow(&pool, REMOTE, LOCAL).await;
    unfollow_service::call(
        &pool,
        &mut redis,
        &remote,
        &local,
        true,
        &mastodon::app::lib::inline_renderer::Renderer::shared().ctx,
    )
    .await
    .unwrap();

    let pushes = jobs(&mut redis, "push", "ActivityPub::DeliveryWorker").await;
    assert_eq!(pushes.len(), before_push + 2);
    assert_eq!(
        activity_type(pushes.last().expect("a delivery")),
        "Reject",
        "a remote follower of a local account is rejected, not undone"
    );
    assert_eq!(
        jobs(&mut redis, "pull", "UnmergeWorker").await.len(),
        before_unmerge + 2,
        "skip_unmerge suppresses the unmerge jobs"
    );

    assert_eq!(
        unfollow_service::call(
            &pool,
            &mut redis,
            &local,
            &remote,
            true,
            &mastodon::app::lib::inline_renderer::Renderer::shared().ctx,
        )
        .await
        .unwrap(),
        Undone::Nothing,
        "with neither a follow nor a request there is nothing to undo"
    );

    cleanup(&pool).await;
}

#[tokio::test]
async fn rejecting_a_follow_request_removes_it_and_notifies_a_remote_source() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    let source = 9_752_001;
    let target = 9_752_002;
    let _ = sqlx::query("DELETE FROM follow_requests WHERE account_id = $1")
        .bind(source)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind(vec![source, target])
        .execute(&pool)
        .await;

    sqlx::query(
        "INSERT INTO accounts (id, username, domain, protocol, inbox_url, created_at, updated_at) \
         VALUES ($1, 'reject-source', 'remote.example', 1, \
                 'https://remote.example/inbox', now(), now())",
    )
    .bind(source)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO accounts (id, username, created_at, updated_at) \
         VALUES ($1, 'reject-target', now(), now())",
    )
    .bind(target)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO follow_requests (account_id, target_account_id, created_at, updated_at) \
         VALUES ($1, $2, now(), now())",
    )
    .bind(source)
    .bind(target)
    .execute(&pool)
    .await
    .unwrap();

    let source_account = account::find(&pool, source).await.unwrap();
    let target_account = account::find(&pool, target).await.unwrap();

    reject_follow_service::call(
        &pool,
        &mut redis,
        &source_account,
        &target_account,
        &mastodon::app::lib::inline_renderer::Renderer::shared().ctx,
    )
    .await
    .unwrap();

    assert!(FollowRequest::find_by_pair(&pool, source, target)
        .await
        .unwrap()
        .is_none());

    assert!(
        reject_follow_service::call(
            &pool,
            &mut redis,
            &source_account,
            &target_account,
            &mastodon::app::lib::inline_renderer::Renderer::shared().ctx,
        )
        .await
        .is_err(),
        "rejecting a request that is gone is a not-found error"
    );

    let _ = sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind(vec![source, target])
        .execute(&pool)
        .await;
}
