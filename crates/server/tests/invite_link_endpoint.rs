//! `/invite/:code` is two actions on one path: `api/v1/invites#show` for JSON and
//! `auth/registrations#new` for a browser. The route is mounted with the API's, whose layer gives
//! every response the API's `default-src 'none'` policy; the sign-up page must keep its own, or
//! the browser blocks every script, stylesheet and icon on it.
use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use mastodon::config::{Env, RailsEnv};
use mastodon::models::invite::Invite;
use mastodon::AppState;
use redis::aio::ConnectionManager;
use sqlx::PgPool;
use tower::ServiceExt;

const ACCOUNT_ID: i64 = 9_611_001;
const USER_ID: i64 = 9_611_002;
const BROWSER_ACCEPT: &str =
    "text/html,application/xhtml+xml,application/xml;q=0.9,image/avif,image/webp,*/*;q=0.8";

fn state(pool: PgPool, redis: ConnectionManager) -> AppState {
    let env = Env::from([
        ("RAILS_ENV".to_owned(), "production".to_owned()),
        ("LOCAL_DOMAIN".to_owned(), "example.test".to_owned()),
        (
            "SECRET_KEY_BASE".to_owned(),
            "invite-link-endpoint-secret".to_owned(),
        ),
    ]);
    crate::support::app::state(
        pool,
        redis.clone(),
        redis,
        env,
        RailsEnv::Production,
        crate::support::app::PAGE_MANIFEST,
    )
}

async fn cleanup(pool: &PgPool) {
    for sql in [
        "DELETE FROM invites WHERE user_id = $1",
        "DELETE FROM users WHERE id = $1",
    ] {
        let _ = sqlx::query(sql).bind(USER_ID).execute(pool).await;
    }
    let _ = sqlx::query("DELETE FROM accounts WHERE id = $1")
        .bind(ACCOUNT_ID)
        .execute(pool)
        .await;
}

async fn policy_of(state: AppState, path: &str, accept: &str) -> (StatusCode, String) {
    let request = Request::builder()
        .method(Method::GET)
        .uri(path)
        .extension(axum::extract::ConnectInfo(std::net::SocketAddr::from((
            [127, 0, 0, 1],
            0,
        ))))
        .header("host", "example.test")
        .header("x-forwarded-proto", "https")
        .header(header::ACCEPT, accept);
    let response = mastodon::router(state)
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let policy = response
        .headers()
        .get("content-security-policy")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    (response.status(), policy)
}

#[tokio::test]
async fn the_invite_page_keeps_the_page_policy_and_its_json_the_api_one() {
    let Some((pool, redis)) = crate::support::db::pg_and_redis("redis://127.0.0.1:6379/5").await
    else {
        return;
    };
    cleanup(&pool).await;
    sqlx::query(
        "INSERT INTO accounts (id, username, created_at, updated_at) VALUES ($1, 'invite-link-endpoint', now(), now())",
    )
    .bind(ACCOUNT_ID)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO users (id, account_id, email, confirmed_at, approved, created_at, updated_at) \
         VALUES ($1, $2, 'invite-link-endpoint@example.com', now(), true, now(), now())",
    )
    .bind(USER_ID)
    .bind(ACCOUNT_ID)
    .execute(&pool)
    .await
    .unwrap();
    let invite = Invite::create(&pool, USER_ID, false, None, Some(1), None)
        .await
        .expect("create invite");
    let path = format!("/invite/{}", invite.code);
    let state = state(pool.clone(), redis);

    let (status, page) = policy_of(state.clone(), &path, BROWSER_ACCEPT).await;
    let (json_status, api) = policy_of(state, &path, "application/json").await;
    cleanup(&pool).await;

    assert_eq!(status, StatusCode::OK);
    assert!(page.contains("script-src 'self'"), "{page}");
    assert!(page.contains("'nonce-"), "{page}");
    assert_eq!(json_status, StatusCode::OK);
    assert_eq!(
        api,
        "default-src 'none'; frame-ancestors 'none'; form-action 'none'"
    );
}
