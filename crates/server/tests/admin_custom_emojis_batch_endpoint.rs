use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use mastodon::models::user_role::Privilege;
use mastodon::AppState;
use tower::ServiceExt;

const SECRET: &str = "admin-custom-emojis-batch-secret";

use crate::support::admin::{cleanup, seed, Ids};

const ADMIN: Ids = Ids {
    account: 9_698_700_001,
    user: 9_698_700_002,
    role: 9_698_700_003,
    session: "admin-custom-emojis-batch",
};
const EMOJI: i64 = 9_698_700_010;

async fn post(state: &AppState, cookie: &str, token: &str, body: String) -> (StatusCode, String) {
    let request = Request::builder()
        .method(Method::POST)
        .uri("/admin/custom_emojis/batch")
        .header(header::HOST, "example.test")
        .header("x-forwarded-proto", "https")
        .header(header::COOKIE, cookie)
        .header("x-csrf-token", token)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .extension(axum::extract::ConnectInfo(std::net::SocketAddr::from((
            [127, 0, 0, 1],
            0,
        ))))
        .body(Body::from(body))
        .unwrap();
    let response = mastodon::router(state.clone())
        .oneshot(request)
        .await
        .unwrap();
    let status = response.status();
    let flash = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .collect::<Vec<_>>()
        .join("; ");
    (status, flash)
}

/// The batch asks permission by policy method, `destroy` for its Delete button. The controller
/// once answered only to the button's name, so deleting a custom emoji was never permitted.
#[tokio::test]
async fn the_batch_delete_button_deletes_the_selected_emoji() {
    let Some((pool, redis)) = crate::support::db::pg_and_redis("redis://127.0.0.1:6379/5").await
    else {
        return;
    };
    let Some(worker_redis) = crate::support::db::redis_from(
        "TEST_ADMIN_CUSTOM_EMOJIS_REDIS_URL",
        "redis://127.0.0.1:6379/12",
    )
    .await
    else {
        return;
    };
    let _ = sqlx::query("DELETE FROM custom_emojis WHERE id=$1")
        .bind(EMOJI)
        .execute(&pool)
        .await;
    cleanup(&pool, ADMIN).await;
    seed(&pool, ADMIN, Privilege::ManageCustomEmojis.bit()).await;
    sqlx::query(
        "INSERT INTO custom_emojis (id,shortcode,created_at,updated_at) \
         VALUES ($1,'adminbatchdelete',now(),now())",
    )
    .bind(EMOJI)
    .execute(&pool)
    .await
    .unwrap();
    let state = crate::support::admin::state(pool.clone(), redis, worker_redis, SECRET);
    let (cookie, token) = crate::support::admin::signed_in(ADMIN, SECRET);

    let (status, _) = post(
        &state,
        &cookie,
        &token,
        format!("delete=&form_custom_emoji_batch%5Bcustom_emoji_ids%5D%5B%5D={EMOJI}"),
    )
    .await;
    assert_eq!(status, StatusCode::FOUND);
    let left: Option<i64> = sqlx::query_scalar("SELECT id FROM custom_emojis WHERE id=$1")
        .bind(EMOJI)
        .fetch_optional(&pool)
        .await
        .unwrap();
    assert_eq!(left, None, "the emoji is still there");

    cleanup(&pool, ADMIN).await;
}
