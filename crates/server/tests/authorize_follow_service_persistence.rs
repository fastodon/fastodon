use crate::support::jobs::stream_job_payloads;
use mastodon::app::services::authorize_follow_service::{self, Options};
use mastodon::app::workers::authorize_follow_worker;
use mastodon::models::account;
use mastodon::models::follow::Follow;
use mastodon::models::follow_request::FollowRequest;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

const TARGET: i64 = 9_784_001;
const LOCAL_SOURCE: i64 = 9_784_002;
const REMOTE_SOURCE: i64 = 9_784_003;
const LOCAL_REQUEST: i64 = 9_784_101;
const REMOTE_REQUEST: i64 = 9_784_102;

async fn connect() -> Option<(PgPool, ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379").await
}

async fn cleanup(pool: &PgPool) {
    let _ =
        sqlx::query("DELETE FROM follows WHERE account_id = ANY($1) AND target_account_id = $2")
            .bind(vec![LOCAL_SOURCE, REMOTE_SOURCE])
            .bind(TARGET)
            .execute(pool)
            .await;
    let _ = sqlx::query("DELETE FROM follow_requests WHERE id = ANY($1)")
        .bind(vec![LOCAL_REQUEST, REMOTE_REQUEST])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind(vec![TARGET, LOCAL_SOURCE, REMOTE_SOURCE])
        .execute(pool)
        .await;
}

async fn seed(pool: &PgPool) {
    sqlx::query(
        "INSERT INTO accounts (id, username, uri, inbox_url, created_at, updated_at) \
         VALUES ($1, 'authorize-target', 'https://local.example/users/authorize-target', '', now(), now()), \
                ($2, 'authorize-local', 'https://local.example/users/authorize-local', '', now(), now())",
    )
    .bind(TARGET)
    .bind(LOCAL_SOURCE)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO accounts \
         (id, username, domain, protocol, uri, inbox_url, created_at, updated_at) \
         VALUES ($1, 'authorize-remote', 'remote.example', 1, \
                 'https://remote.example/users/authorize-remote', \
                 'https://remote.example/inbox', now(), now())",
    )
    .bind(REMOTE_SOURCE)
    .execute(pool)
    .await
    .unwrap();
    for (id, source, uri) in [
        (
            LOCAL_REQUEST,
            LOCAL_SOURCE,
            "https://local.example/users/authorize-local#follows/local",
        ),
        (
            REMOTE_REQUEST,
            REMOTE_SOURCE,
            "https://remote.example/follows/remote",
        ),
    ] {
        sqlx::query(
            "INSERT INTO follow_requests \
             (id, account_id, target_account_id, uri, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, now(), now())",
        )
        .bind(id)
        .bind(source)
        .bind(TARGET)
        .bind(uri)
        .execute(pool)
        .await
        .unwrap();
    }
}

async fn jobs(redis: &mut ConnectionManager, queue: &str, class: &str) -> Vec<serde_json::Value> {
    let raw: Vec<String> = stream_job_payloads(redis, queue).await;
    raw.iter()
        .filter_map(|item| serde_json::from_str::<serde_json::Value>(item).ok())
        .filter(|job| job["class"] == class)
        .filter(|job| {
            job["args"].as_array().is_some_and(|args| {
                args.iter()
                    .any(|arg| arg == TARGET || arg == LOCAL_SOURCE || arg == REMOTE_SOURCE)
            })
        })
        .collect()
}

#[tokio::test]
async fn persisted_and_synthetic_authorization_route_merges_and_accepts() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    cleanup(&pool).await;
    seed(&pool).await;
    let target = account::find(&pool, TARGET).await.unwrap();
    let remote = account::find(&pool, REMOTE_SOURCE).await.unwrap();
    let renderer = mastodon::app::lib::inline_renderer::Renderer::shared();
    let before_merges = jobs(&mut redis, "default", "MergeWorker").await.len();
    let before_deliveries = jobs(&mut redis, "push", "ActivityPub::DeliveryWorker")
        .await
        .len();

    authorize_follow_worker::perform(&pool, &mut redis, renderer, LOCAL_SOURCE, TARGET)
        .await
        .unwrap();
    assert!(FollowRequest::find_by_pair(&pool, LOCAL_SOURCE, TARGET)
        .await
        .unwrap()
        .is_none());
    assert!(Follow::find_by_pair(&pool, LOCAL_SOURCE, TARGET)
        .await
        .unwrap()
        .is_some());
    assert_eq!(
        jobs(&mut redis, "default", "MergeWorker").await.len(),
        before_merges + 1
    );
    authorize_follow_worker::perform(&pool, &mut redis, renderer, -1, TARGET)
        .await
        .unwrap();

    let remote_result = authorize_follow_service::call(
        &pool,
        &mut redis,
        &remote,
        &target,
        &Options::default(),
        &renderer.ctx,
    )
    .await
    .unwrap();
    assert_eq!(remote_result.request_id, Some(REMOTE_REQUEST));
    assert!(Follow::find_by_pair(&pool, REMOTE_SOURCE, TARGET)
        .await
        .unwrap()
        .is_some());
    let deliveries = jobs(&mut redis, "push", "ActivityPub::DeliveryWorker").await;
    assert_eq!(deliveries.len(), before_deliveries + 1);
    let persisted: serde_json::Value =
        serde_json::from_str(deliveries.last().unwrap()["args"][0].as_str().unwrap()).unwrap();
    assert_eq!(persisted["type"], "Accept");
    assert_eq!(persisted["object"]["id"], remote_result.uri.unwrap());

    let synthetic_uri = "https://remote.example/follows/synthetic";
    let synthetic = authorize_follow_service::call(
        &pool,
        &mut redis,
        &remote,
        &target,
        &Options {
            skip_follow_request: true,
            follow_request_uri: Some(synthetic_uri.to_owned()),
        },
        &renderer.ctx,
    )
    .await
    .unwrap();
    assert_eq!(synthetic.request_id, None);
    assert_eq!(synthetic.follow_id, None);
    let deliveries = jobs(&mut redis, "push", "ActivityPub::DeliveryWorker").await;
    assert_eq!(deliveries.len(), before_deliveries + 2);
    let synthetic_payload = deliveries
        .iter()
        .filter_map(|job| serde_json::from_str::<serde_json::Value>(job["args"][0].as_str()?).ok())
        .find(|payload| payload["object"]["id"] == synthetic_uri)
        .unwrap();
    assert!(synthetic_payload["id"]
        .as_str()
        .is_some_and(|id| id.ends_with("#accepts/follows/")));
    assert_eq!(synthetic_payload["object"]["id"], synthetic_uri);
    cleanup(&pool).await;
}
