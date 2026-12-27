use crate::support::jobs::stream_job_payloads;
use mastodon::app::services::favourite_service;
use mastodon::models::account;
use mastodon::models::status::StatusRow;
use mastodon::models::trends;
use redis::aio::ConnectionManager;
use redis::AsyncCommands;
use sqlx::PgPool;

const FAN: i64 = 9_741_001;
const LOCAL_AUTHOR: i64 = 9_741_002;
const REMOTE_AUTHOR: i64 = 9_741_003;
const LOCAL_STATUS: i64 = 9_741_101;
const REMOTE_STATUS: i64 = 9_741_102;

async fn connect() -> Option<(PgPool, ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379").await
}

async fn seed(pool: &PgPool) {
    for (id, slug) in [(FAN, "fan"), (LOCAL_AUTHOR, "local")] {
        sqlx::query(
            "INSERT INTO accounts (id, username, discoverable, created_at, updated_at) \
             VALUES ($1, $2, true, now(), now())",
        )
        .bind(id)
        .bind(format!("fav-{slug}"))
        .execute(pool)
        .await
        .unwrap();
    }

    sqlx::query(
        "INSERT INTO accounts (id, username, domain, protocol, inbox_url, discoverable, \
         created_at, updated_at) \
         VALUES ($1, 'fav-remote', 'remote.example', 1, 'https://remote.example/inbox', true, \
                 now(), now())",
    )
    .bind(REMOTE_AUTHOR)
    .execute(pool)
    .await
    .unwrap();

    for (status, author) in [(LOCAL_STATUS, LOCAL_AUTHOR), (REMOTE_STATUS, REMOTE_AUTHOR)] {
        sqlx::query(
            "INSERT INTO statuses (id, account_id, text, visibility, language, \
             created_at, updated_at) \
             VALUES ($1, $2, 'hello', 0, 'en', now() - interval '1 hour', now())",
        )
        .bind(status)
        .bind(author)
        .execute(pool)
        .await
        .unwrap();
    }
}

async fn cleanup(pool: &PgPool, redis: &mut ConnectionManager) {
    let _ = sqlx::query("DELETE FROM favourites WHERE account_id = $1")
        .bind(FAN)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM notifications WHERE account_id = ANY($1)")
        .bind(vec![FAN, LOCAL_AUTHOR, REMOTE_AUTHOR])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM status_stats WHERE status_id = ANY($1)")
        .bind(vec![LOCAL_STATUS, REMOTE_STATUS])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM statuses WHERE id = ANY($1)")
        .bind(vec![LOCAL_STATUS, REMOTE_STATUS])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind(vec![FAN, LOCAL_AUTHOR, REMOTE_AUTHOR])
        .execute(pool)
        .await;
    let _: Result<i64, _> = redis
        .srem(
            trends::statuses::used_key(chrono::Utc::now()),
            vec![LOCAL_STATUS, REMOTE_STATUS],
        )
        .await;
}

async fn jobs(redis: &mut ConnectionManager, queue: &str, class: &str) -> Vec<serde_json::Value> {
    let raw: Vec<String> = stream_job_payloads(redis, queue).await;
    raw.iter()
        .filter_map(|item| serde_json::from_str::<serde_json::Value>(item).ok())
        .filter(|job| job["class"] == class)
        .filter(|job| {
            job["args"][0] == serde_json::json!(LOCAL_AUTHOR)
                || job["args"][1] == serde_json::json!(FAN)
        })
        .collect()
}

#[tokio::test]
async fn favouriting_is_idempotent_registers_a_trend_and_routes_its_notification() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    cleanup(&pool, &mut redis).await;
    seed(&pool).await;
    let now = chrono::Utc::now();

    let fan = account::find(&pool, FAN).await.unwrap();
    let local_status = StatusRow::find(&pool, LOCAL_STATUS).await.unwrap();
    let remote_status = StatusRow::find(&pool, REMOTE_STATUS).await.unwrap();

    let before_local = jobs(&mut redis, "default", "LocalNotificationWorker")
        .await
        .len();
    let before_push = jobs(&mut redis, "push", "ActivityPub::DeliveryWorker")
        .await
        .len();

    let favourite = favourite_service::call(
        &pool,
        &mut redis,
        &fan,
        &local_status,
        now,
        &mastodon::app::lib::inline_renderer::Renderer::shared().ctx,
    )
    .await
    .unwrap();

    let again = favourite_service::call(
        &pool,
        &mut redis,
        &fan,
        &local_status,
        now,
        &mastodon::app::lib::inline_renderer::Renderer::shared().ctx,
    )
    .await
    .unwrap();
    assert_eq!(
        again.id, favourite.id,
        "favouriting twice returns the existing favourite"
    );

    assert_eq!(
        jobs(&mut redis, "default", "LocalNotificationWorker")
            .await
            .len(),
        before_local + 1,
        "a local author is notified once, not twice"
    );
    assert_eq!(
        jobs(&mut redis, "push", "ActivityPub::DeliveryWorker")
            .await
            .len(),
        before_push,
        "a local author is never delivered to"
    );

    let used: Vec<i64> = redis
        .smembers(trends::statuses::used_key(now))
        .await
        .unwrap();
    assert!(
        used.contains(&LOCAL_STATUS),
        "an eligible status is registered with the status trends"
    );

    favourite_service::call(
        &pool,
        &mut redis,
        &fan,
        &remote_status,
        now,
        &mastodon::app::lib::inline_renderer::Renderer::shared().ctx,
    )
    .await
    .unwrap();

    let pushes = jobs(&mut redis, "push", "ActivityPub::DeliveryWorker").await;
    assert_eq!(pushes.len(), before_push + 1);
    assert_eq!(
        pushes.first().expect("a delivery")["args"][2],
        "https://remote.example/inbox"
    );
    assert_eq!(
        jobs(&mut redis, "default", "LocalNotificationWorker")
            .await
            .len(),
        before_local + 1,
        "a remote author gets a delivery instead of a local notification"
    );

    cleanup(&pool, &mut redis).await;
}
