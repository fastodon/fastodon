use crate::support::jobs::stream_job_payloads;
use mastodon::app::services::unfavourite_service;
use mastodon::app::workers::unfavourite_worker;
use mastodon::models::account;
use mastodon::models::favourite::Favourite;
use mastodon::models::status::StatusRow;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

const FAN: i64 = 9_731_001;
const LOCAL_AUTHOR: i64 = 9_731_002;
const REMOTE_AUTHOR: i64 = 9_731_003;
const LOCAL_STATUS: i64 = 9_731_101;
const REMOTE_STATUS: i64 = 9_731_102;
const QUEUE: &str = "push";

async fn connect() -> Option<(PgPool, ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379").await
}

async fn seed(pool: &PgPool) {
    for (id, slug) in [(FAN, "fan"), (LOCAL_AUTHOR, "local")] {
        sqlx::query(
            "INSERT INTO accounts (id, username, created_at, updated_at) \
             VALUES ($1, $2, now(), now())",
        )
        .bind(id)
        .bind(format!("unfav-{slug}"))
        .execute(pool)
        .await
        .unwrap();
    }

    sqlx::query(
        "INSERT INTO accounts (id, username, domain, protocol, inbox_url, created_at, updated_at) \
         VALUES ($1, 'unfav-remote', 'remote.example', 1, \
                 'https://remote.example/inbox', now(), now())",
    )
    .bind(REMOTE_AUTHOR)
    .execute(pool)
    .await
    .unwrap();

    for (status, author) in [(LOCAL_STATUS, LOCAL_AUTHOR), (REMOTE_STATUS, REMOTE_AUTHOR)] {
        sqlx::query(
            "INSERT INTO statuses (id, account_id, text, visibility, created_at, updated_at) \
             VALUES ($1, $2, 'hello', 0, now(), now())",
        )
        .bind(status)
        .bind(author)
        .execute(pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO favourites (account_id, status_id, created_at, updated_at) \
             VALUES ($1, $2, now(), now())",
        )
        .bind(FAN)
        .bind(status)
        .execute(pool)
        .await
        .unwrap();
    }
}

async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM favourites WHERE account_id = $1")
        .bind(FAN)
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
}

async fn deliveries(redis: &mut ConnectionManager) -> Vec<serde_json::Value> {
    let raw: Vec<String> = stream_job_payloads(redis, QUEUE).await;
    raw.iter()
        .filter_map(|item| serde_json::from_str::<serde_json::Value>(item).ok())
        .filter(|job| job["class"] == "ActivityPub::DeliveryWorker")
        .filter(|job| job["args"][1] == serde_json::json!(FAN))
        .collect()
}

#[tokio::test]
async fn unfavouriting_destroys_the_row_and_undoes_only_toward_remote_authors() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    cleanup(&pool).await;
    seed(&pool).await;

    let fan = account::find(&pool, FAN).await.unwrap();
    let local_status = StatusRow::find(&pool, LOCAL_STATUS).await.unwrap();

    let before = deliveries(&mut redis).await.len();

    let removed = unfavourite_service::call(
        &pool,
        &mut redis,
        &fan,
        &local_status,
        &mastodon::app::lib::inline_renderer::Renderer::shared().ctx,
    )
    .await
    .unwrap();
    assert_eq!(removed.status_id, LOCAL_STATUS);
    assert!(Favourite::find_by_pair(&pool, FAN, LOCAL_STATUS)
        .await
        .unwrap()
        .is_none());
    assert_eq!(
        deliveries(&mut redis).await.len(),
        before,
        "a local author is never delivered to"
    );

    assert!(
        unfavourite_service::call(
            &pool,
            &mut redis,
            &fan,
            &local_status,
            &mastodon::app::lib::inline_renderer::Renderer::shared().ctx
        )
        .await
        .is_err(),
        "unfavouriting what was never favourited is a not-found error"
    );

    let renderer = mastodon::app::lib::inline_renderer::Renderer::shared();
    unfavourite_worker::perform(&pool, &mut redis, renderer, FAN, REMOTE_STATUS)
        .await
        .unwrap();
    unfavourite_worker::perform(&pool, &mut redis, renderer, -1, REMOTE_STATUS)
        .await
        .unwrap();

    let jobs = deliveries(&mut redis).await;
    assert_eq!(jobs.len(), before + 1);
    let job = jobs.first().expect("a delivery job");
    assert_eq!(job["args"][2], "https://remote.example/inbox");
    let payload: serde_json::Value =
        serde_json::from_str(job["args"][0].as_str().unwrap()).unwrap();
    assert_eq!(payload["type"], "Undo");
    assert_eq!(payload["object"]["type"], "Like");

    cleanup(&pool).await;
}
