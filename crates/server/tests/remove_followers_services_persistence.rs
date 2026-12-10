use crate::support::jobs::stream_job_payloads;
use mastodon::app::services::{
    remove_domains_from_followers_service, remove_from_followers_service,
};
use mastodon::models::account;
use mastodon::models::follow::Follow;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

const SOURCE: i64 = 9_783_001;
const GOOD: i64 = 9_783_002;
const BAD: i64 = 9_783_003;
const LOCAL: i64 = 9_783_004;
const GOOD_FOLLOW: i64 = 9_783_101;
const BAD_FOLLOW: i64 = 9_783_102;
const LOCAL_FOLLOW: i64 = 9_783_103;

async fn connect() -> Option<(PgPool, ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379").await
}

async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM follows WHERE id = ANY($1)")
        .bind(vec![GOOD_FOLLOW, BAD_FOLLOW, LOCAL_FOLLOW])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind(vec![SOURCE, GOOD, BAD, LOCAL])
        .execute(pool)
        .await;
}

async fn seed(pool: &PgPool) {
    sqlx::query(
        "INSERT INTO accounts \
         (id, username, uri, inbox_url, created_at, updated_at) \
         VALUES ($1, 'remove-source', 'https://local.example/users/remove-source', '', now(), now()), \
                ($2, 'remove-local', 'https://local.example/users/remove-local', '', now(), now())",
    )
    .bind(SOURCE)
    .bind(LOCAL)
    .execute(pool)
    .await
    .unwrap();
    for (id, username, domain) in [
        (GOOD, "remove-good", "good.example"),
        (BAD, "remove-bad", "bad.example"),
    ] {
        sqlx::query(
            "INSERT INTO accounts \
             (id, username, domain, protocol, uri, inbox_url, created_at, updated_at) \
             VALUES ($1, $2, $3, 1, $4, $5, now(), now())",
        )
        .bind(id)
        .bind(username)
        .bind(domain)
        .bind(format!("https://{domain}/users/{username}"))
        .bind(format!("https://{domain}/inbox"))
        .execute(pool)
        .await
        .unwrap();
    }
    for (id, follower) in [
        (GOOD_FOLLOW, GOOD),
        (BAD_FOLLOW, BAD),
        (LOCAL_FOLLOW, LOCAL),
    ] {
        sqlx::query(
            "INSERT INTO follows \
             (id, account_id, target_account_id, created_at, updated_at) \
             VALUES ($1, $2, $3, now(), now())",
        )
        .bind(id)
        .bind(follower)
        .bind(SOURCE)
        .execute(pool)
        .await
        .unwrap();
    }
}

async fn deliveries(redis: &mut ConnectionManager) -> Vec<serde_json::Value> {
    let raw: Vec<String> = stream_job_payloads(redis, "push").await;
    raw.iter()
        .filter_map(|item| serde_json::from_str::<serde_json::Value>(item).ok())
        .filter(|job| job["class"] == "ActivityPub::DeliveryWorker")
        .filter(|job| job["args"][1] == SOURCE)
        .collect()
}

#[tokio::test]
async fn account_and_domain_removal_destroy_selected_follows_and_reject_remote_activitypub() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    cleanup(&pool).await;
    seed(&pool).await;
    let source = account::find(&pool, SOURCE).await.unwrap();
    let renderer = mastodon::app::lib::inline_renderer::Renderer::shared();
    let expected_actor = renderer
        .ctx
        .uri_for(
            &mastodon::app::lib::activitypub::tag_manager::Target::Account(
                mastodon::app::lib::inline_renderer::account_ref(&source),
            ),
        )
        .unwrap();
    let before = deliveries(&mut redis).await.len();

    remove_domains_from_followers_service::call(
        &pool,
        &mut redis,
        &source,
        &["bad.example".to_owned()],
        &renderer.ctx,
    )
    .await
    .unwrap();
    assert!(Follow::find_by_pair(&pool, BAD, SOURCE)
        .await
        .unwrap()
        .is_none());
    assert!(Follow::find_by_pair(&pool, GOOD, SOURCE)
        .await
        .unwrap()
        .is_some());
    assert!(Follow::find_by_pair(&pool, LOCAL, SOURCE)
        .await
        .unwrap()
        .is_some());
    assert_eq!(deliveries(&mut redis).await.len(), before + 1);

    remove_from_followers_service::call(&pool, &mut redis, &source, &[GOOD, LOCAL], &renderer.ctx)
        .await
        .unwrap();
    assert!(Follow::find_by_pair(&pool, GOOD, SOURCE)
        .await
        .unwrap()
        .is_none());
    assert!(Follow::find_by_pair(&pool, LOCAL, SOURCE)
        .await
        .unwrap()
        .is_none());
    let jobs = deliveries(&mut redis).await;
    assert_eq!(jobs.len(), before + 2);
    for job in jobs.iter().skip(before) {
        let payload: serde_json::Value =
            serde_json::from_str(job["args"][0].as_str().unwrap()).unwrap();
        assert_eq!(payload["type"], "Reject");
        assert_eq!(payload["actor"], expected_actor);
        assert_eq!(payload["object"]["type"], "Follow");
    }
    cleanup(&pool).await;
}
