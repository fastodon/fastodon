use crate::support::jobs::stream_job_payloads;
use mastodon::app::services::unblock_service;
use mastodon::models::account;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

const BLOCKER: i64 = 9_721_001;
const LOCAL_TARGET: i64 = 9_721_002;
const REMOTE_TARGET: i64 = 9_721_003;
const QUEUE: &str = "push";

async fn connect() -> Option<(PgPool, ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379").await
}

async fn seed(pool: &PgPool) {
    sqlx::query(
        "INSERT INTO accounts (id, username, created_at, updated_at) \
         VALUES ($1, 'unblock-blocker', now(), now())",
    )
    .bind(BLOCKER)
    .execute(pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO accounts (id, username, created_at, updated_at) \
         VALUES ($1, 'unblock-local', now(), now())",
    )
    .bind(LOCAL_TARGET)
    .execute(pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO accounts (id, username, domain, protocol, inbox_url, created_at, updated_at) \
         VALUES ($1, 'unblock-remote', 'remote.example', 1, \
                 'https://remote.example/inbox', now(), now())",
    )
    .bind(REMOTE_TARGET)
    .execute(pool)
    .await
    .unwrap();

    for target in [LOCAL_TARGET, REMOTE_TARGET] {
        sqlx::query(
            "INSERT INTO blocks (account_id, target_account_id, created_at, updated_at) \
             VALUES ($1, $2, now(), now())",
        )
        .bind(BLOCKER)
        .bind(target)
        .execute(pool)
        .await
        .unwrap();
    }
}

async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM blocks WHERE account_id = $1")
        .bind(BLOCKER)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind(vec![BLOCKER, LOCAL_TARGET, REMOTE_TARGET])
        .execute(pool)
        .await;
}

async fn deliveries(redis: &mut ConnectionManager) -> Vec<serde_json::Value> {
    let raw: Vec<String> = stream_job_payloads(redis, QUEUE).await;
    raw.iter()
        .filter_map(|item| serde_json::from_str::<serde_json::Value>(item).ok())
        .filter(|job| job["class"] == "ActivityPub::DeliveryWorker")
        .filter(|job| job["args"][1] == serde_json::json!(BLOCKER))
        .collect()
}

#[tokio::test]
async fn unblocking_removes_the_row_and_delivers_only_to_remote_targets() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    cleanup(&pool).await;
    seed(&pool).await;

    let blocker = account::find(&pool, BLOCKER).await.unwrap();
    let local = account::find(&pool, LOCAL_TARGET).await.unwrap();
    let remote = account::find(&pool, REMOTE_TARGET).await.unwrap();

    let before = deliveries(&mut redis).await.len();

    assert!(
        unblock_service::call(
            &pool,
            &mut redis,
            &blocker,
            &local,
            &mastodon::app::lib::inline_renderer::Renderer::shared().ctx
        )
        .await
        .unwrap(),
        "unblocking a blocked account reports that it happened"
    );
    assert_eq!(
        deliveries(&mut redis).await.len(),
        before,
        "a local target is never delivered to"
    );

    assert!(
        !unblock_service::call(
            &pool,
            &mut redis,
            &blocker,
            &local,
            &mastodon::app::lib::inline_renderer::Renderer::shared().ctx
        )
        .await
        .unwrap(),
        "unblocking an account that is not blocked is a no-op"
    );

    assert!(unblock_service::call(
        &pool,
        &mut redis,
        &blocker,
        &remote,
        &mastodon::app::lib::inline_renderer::Renderer::shared().ctx,
    )
    .await
    .unwrap());

    let jobs = deliveries(&mut redis).await;
    assert_eq!(
        jobs.len(),
        before + 1,
        "the remote target gets one delivery"
    );
    let job = jobs.last().expect("a delivery job");
    let payload: serde_json::Value =
        serde_json::from_str(job["args"][0].as_str().expect("a payload")).expect("JSON");
    assert_eq!(payload["type"], "Undo");
    assert_eq!(payload["object"]["type"], "Block");
    assert_eq!(job["args"][2], "https://remote.example/inbox");

    let remaining: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM blocks WHERE account_id = $1")
        .bind(BLOCKER)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(remaining, 0);

    cleanup(&pool).await;
}
