use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use mastodon::models::user_role::Privilege;
use mastodon::AppState;
use tower::ServiceExt;

const SECRET: &str = "admin-accounts-endpoint-secret";

use crate::support::admin::{cleanup, seed, Ids};

const MODERATOR: Ids = Ids {
    account: 9_698_600_001,
    user: 9_698_600_002,
    role: 9_698_600_003,
    session: "admin-accounts-endpoint",
};

async fn get(state: &AppState, uri: &str, cookie: &str) -> (StatusCode, String) {
    let request = Request::builder()
        .method(Method::GET)
        .uri(uri)
        .header(header::HOST, "example.test")
        .header("x-forwarded-proto", "https")
        .header(header::COOKIE, cookie)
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
    (status, String::from_utf8_lossy(&bytes).into_owned())
}

/// The accounts list reads each user's sign-up reason from `user_invite_requests`. It once named
/// a table that does not exist, so the list and every filter of it answered 500.
#[tokio::test]
async fn the_accounts_list_loads_users_with_a_sign_up_reason() {
    let Some((pool, redis)) = crate::support::db::pg_and_redis("redis://127.0.0.1:6379/5").await
    else {
        return;
    };
    let Some(worker_redis) = crate::support::db::redis_from(
        "TEST_ADMIN_ACCOUNTS_REDIS_URL",
        "redis://127.0.0.1:6379/12",
    )
    .await
    else {
        return;
    };
    let _ = sqlx::query("DELETE FROM user_invite_requests WHERE user_id=$1")
        .bind(MODERATOR.user)
        .execute(&pool)
        .await;
    cleanup(&pool, MODERATOR).await;
    seed(&pool, MODERATOR, Privilege::ManageUsers.bit()).await;
    sqlx::query(
        "INSERT INTO user_invite_requests (user_id,text,created_at,updated_at) \
         VALUES ($1,'admin-accounts-endpoint-reason',now(),now())",
    )
    .bind(MODERATOR.user)
    .execute(&pool)
    .await
    .unwrap();
    let state = crate::support::admin::state(pool.clone(), redis, worker_redis, SECRET);
    let (cookie, _) = crate::support::admin::signed_in(MODERATOR, SECRET);

    for uri in [
        "/admin/accounts",
        "/admin/accounts?origin=local",
        "/admin/accounts?username=admin_accounts_endpoint",
    ] {
        let (status, body) = get(&state, uri, &cookie).await;
        assert_eq!(status, StatusCode::OK, "{uri}: {body}");
    }
    let (_, body) = get(
        &state,
        "/admin/accounts?username=admin_accounts_endpoint",
        &cookie,
    )
    .await;
    assert!(body.contains("admin_accounts_endpoint"), "{body}");

    let _ = sqlx::query("DELETE FROM user_invite_requests WHERE user_id=$1")
        .bind(MODERATOR.user)
        .execute(&pool)
        .await;
    cleanup(&pool, MODERATOR).await;
}
