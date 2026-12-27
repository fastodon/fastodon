use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use mastodon::config::{Env, RailsEnv};
use mastodon::AppState;
use sqlx::PgPool;
use tower::ServiceExt;

const ACCOUNT: i64 = 9_698_800_001;

fn env() -> Env {
    Env::from([
        ("RAILS_ENV".to_owned(), "production".to_owned()),
        ("LOCAL_DOMAIN".to_owned(), "example.test".to_owned()),
        (
            "SECRET_KEY_BASE".to_owned(),
            "head-not-found-endpoint-secret".to_owned(),
        ),
    ])
}

fn state(pool: PgPool, redis: redis::aio::ConnectionManager) -> AppState {
    let env = env();
    crate::support::app::state(pool, redis.clone(), redis, env, RailsEnv::Production, "{}")
}

async fn request(state: &AppState, method: &str, uri: &str) -> (StatusCode, Vec<u8>) {
    let request = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::HOST, "example.test")
        .header("x-forwarded-proto", "https")
        .extension(axum::extract::ConnectInfo(std::net::SocketAddr::from((
            [127, 0, 0, 1],
            0,
        ))))
        .body(Body::empty())
        .unwrap();
    let response = mastodon::router(state.clone())
        .oneshot(request)
        .await
        .unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    (status, bytes.to_vec())
}

/// `head 404`: an API that is turned off answers with no body, where a missing record has JSON.
#[tokio::test]
async fn a_disabled_api_answers_404_without_a_body() {
    let Some((pool, redis)) = crate::support::db::pg_and_redis("redis://127.0.0.1:6379/5").await
    else {
        return;
    };
    let _ = sqlx::query("DELETE FROM accounts WHERE id=$1")
        .bind(ACCOUNT)
        .execute(&pool)
        .await;
    sqlx::query(
        "INSERT INTO accounts (id,username,created_at,updated_at) \
         VALUES ($1,'headnotfound',now(),now())",
    )
    .bind(ACCOUNT)
    .execute(&pool)
    .await
    .unwrap();
    let state = state(pool.clone(), redis);

    // Domain blocks are hidden by default; email subscriptions are off unless configured.
    let blocks = request(&state, "GET", "/api/v1/instance/domain_blocks").await;
    let subscriptions = request(
        &state,
        "POST",
        &format!("/api/v1/accounts/{ACCOUNT}/email_subscriptions"),
    )
    .await;
    sqlx::query("DELETE FROM accounts WHERE id=$1")
        .bind(ACCOUNT)
        .execute(&pool)
        .await
        .unwrap();

    assert_eq!(blocks, (StatusCode::NOT_FOUND, Vec::new()));
    assert_eq!(subscriptions, (StatusCode::NOT_FOUND, Vec::new()));
}
