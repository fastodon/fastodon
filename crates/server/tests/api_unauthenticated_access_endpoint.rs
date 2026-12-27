use axum::body::Body;
use axum::http::{Method, Request};
use mastodon::config::{Env, RailsEnv};
use tower::ServiceExt;

/// Whether `require_authenticated_user!` turned the unauthenticated request away.
async fn turned_away(
    pool: &sqlx::PgPool,
    redis: &redis::aio::ConnectionManager,
    limited_federation_mode: bool,
    method: Method,
    path: &str,
) -> bool {
    let mut pairs = vec![
        ("RAILS_ENV".to_owned(), "production".to_owned()),
        ("LOCAL_DOMAIN".to_owned(), "example.test".to_owned()),
        (
            "SECRET_KEY_BASE".to_owned(),
            "unauthenticated-access".to_owned(),
        ),
        (
            "DISALLOW_UNAUTHENTICATED_API_ACCESS".to_owned(),
            "true".to_owned(),
        ),
    ];
    if limited_federation_mode {
        pairs.push(("LIMITED_FEDERATION_MODE".to_owned(), "true".to_owned()));
    }
    let state = crate::support::app::state(
        pool.clone(),
        redis.clone(),
        redis.clone(),
        pairs.into_iter().collect::<Env>(),
        RailsEnv::Production,
        "{}",
    );
    let response = mastodon::router(state)
        .oneshot(
            Request::builder()
                .method(method)
                .uri(path)
                .header("host", "example.test")
                .header("x-forwarded-proto", "https")
                .extension(axum::extract::ConnectInfo(std::net::SocketAddr::from((
                    [127, 0, 0, 1],
                    40000,
                ))))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    String::from_utf8_lossy(&body)
        .contains(mastodon::app::controllers::api::base_controller::UNAUTHENTICATED_MESSAGE)
}

#[tokio::test]
async fn only_the_controllers_that_skip_upstream_are_exempt() {
    let Some((pool, redis)) = crate::support::db::pg_and_redis("redis://127.0.0.1:6379").await
    else {
        return;
    };
    for (method, path) in [
        (Method::GET, "/api/oembed"),
        (Method::POST, "/api/v1/apps"),
        (Method::POST, "/api/v1/accounts"),
        (Method::GET, "/api/v1/instance/rules"),
        (Method::GET, "/invite/abc.json"),
    ] {
        assert!(
            !turned_away(&pool, &redis, false, method.clone(), path).await,
            "{method} {path} skips require_authenticated_user!"
        );
    }
    for (method, path) in [
        (Method::GET, "/api/v1/accounts/1"),
        (Method::GET, "/api/v1/timelines/public"),
    ] {
        assert!(
            turned_away(&pool, &redis, false, method.clone(), path).await,
            "{method} {path} requires an authenticated user"
        );
    }

    assert!(!turned_away(&pool, &redis, true, Method::GET, "/api/v1/instance").await);
    for path in ["/api/v1/instance/rules", "/api/v1/peers/search"] {
        assert!(
            turned_away(&pool, &redis, true, Method::GET, path).await,
            "{path} requires an authenticated user in limited federation mode"
        );
    }
}
