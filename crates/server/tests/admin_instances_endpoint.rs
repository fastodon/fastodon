use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use mastodon::models::user_role::Privilege;
use tower::ServiceExt;

const SECRET: &str = "admin-instances-endpoint-secret";

use crate::support::admin::{cleanup, seed, Ids};

const ADMIN: Ids = Ids {
    account: 9_698_800_001,
    user: 9_698_800_002,
    role: 9_698_800_003,
    session: "admin-instances-endpoint",
};

/// `set_instance` is `Instance.find_or_initialize_by`: a domain the instances view has not picked
/// up, such as one blocked a moment ago, still has its page. The port once answered 404.
#[tokio::test]
async fn a_domain_not_in_the_instances_view_still_has_its_page() {
    let Some((pool, redis)) = crate::support::db::pg_and_redis("redis://127.0.0.1:6379/5").await
    else {
        return;
    };
    let Some(worker_redis) = crate::support::db::redis_from(
        "TEST_ADMIN_INSTANCES_REDIS_URL",
        "redis://127.0.0.1:6379/12",
    )
    .await
    else {
        return;
    };
    cleanup(&pool, ADMIN).await;
    seed(&pool, ADMIN, Privilege::ManageFederation.bit()).await;
    let state = crate::support::admin::state(pool.clone(), redis, worker_redis, SECRET);
    let (cookie, _) = crate::support::admin::signed_in(ADMIN, SECRET);

    let request = Request::builder()
        .uri("/admin/instances/never-seen.example")
        .header(header::HOST, "example.test")
        .header("x-forwarded-proto", "https")
        .header(header::COOKIE, cookie)
        .extension(axum::extract::ConnectInfo(std::net::SocketAddr::from((
            [127, 0, 0, 1],
            0,
        ))))
        .body(Body::empty())
        .unwrap();
    let response = mastodon::router(state).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    let html = String::from_utf8_lossy(&bytes);
    assert_eq!(status, StatusCode::OK, "{html}");
    assert!(html.contains("never-seen.example"), "{html}");

    cleanup(&pool, ADMIN).await;
}
