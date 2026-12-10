use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use mastodon::config::{Env, RailsEnv};
use mastodon::{AppState, AppStateData};
use redis::aio::ConnectionManager;
use sqlx::PgPool;
use tower::ServiceExt;

const SECRET: &str = "error-page-endpoint-secret";

async fn connect() -> Option<(PgPool, ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379/5").await
}

fn state(pool: PgPool, redis: ConnectionManager) -> AppState {
    let env = Env::from([
        ("RAILS_ENV".to_owned(), "production".to_owned()),
        ("LOCAL_DOMAIN".to_owned(), "example.test".to_owned()),
        ("SECRET_KEY_BASE".to_owned(), SECRET.to_owned()),
    ]);
    let request =
        mastodon::app::lib::request::Environment::resolve(&env, RailsEnv::Production).unwrap();
    let vite_config = mastodon::vendor::vite_ruby::Config::resolve(
        &Env::new(),
        RailsEnv::Production,
        env!("CARGO_MANIFEST_DIR"),
    );
    let vite_manifest = mastodon::vendor::vite_ruby::Manifest::load(
        &vite_config,
        &[r#"{
            "themes/default.css":{"file":"assets/default.css","name":"themes/default","isEntry":true},
            "entrypoints/common.ts":{"file":"assets/common.js"},
            "entrypoints/public.tsx":{"file":"assets/public.js"},
            "styles/entrypoints/inert.scss":{"file":"assets/inert.css"},
            "locales/en.json":{"file":"assets/en.json"}
        }"#],
    );
    AppState::new(AppStateData {
        database: mastodon::app::helpers::database_helper::Database::new(pool, None),
        worker_redis: redis.clone(),
        redis,
        env: env.clone(),
        request: request.clone(),
        runtime: std::sync::Arc::new(
            mastodon::app::services::activitypub_context::Runtime::resolve(
                &env,
                RailsEnv::Production,
                request,
            ),
        ),
        vite: mastodon::ViteRuntime {
            config: vite_config,
            manifest: vite_manifest,
        },
        web: mastodon::app::views::page::WebRuntime::resolve(std::path::Path::new(env!(
            "MASTODON_WORKSPACE_ROOT"
        ))),
    })
}

async fn get(state: AppState, uri: &str, accept: Option<&str>) -> (StatusCode, String, String) {
    let mut request = Request::builder()
        .method(Method::GET)
        .uri(uri)
        .extension(axum::extract::ConnectInfo(std::net::SocketAddr::from((
            [127, 0, 0, 1],
            0,
        ))))
        .header("host", "example.test")
        .header("x-forwarded-proto", "https");
    if let Some(value) = accept {
        request = request.header(header::ACCEPT, value);
    }
    let response = mastodon::router(state)
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let content_type = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    let bytes = axum::body::to_bytes(response.into_body(), 4 * 1024 * 1024)
        .await
        .unwrap();
    (
        status,
        content_type,
        String::from_utf8_lossy(&bytes).into_owned(),
    )
}

const BROWSER_ACCEPT: &str =
    "text/html,application/xhtml+xml,application/xml;q=0.9,image/avif,image/webp,*/*;q=0.8";

#[tokio::test]
async fn an_html_request_for_a_missing_record_renders_the_error_page() {
    let Some((pool, redis)) = connect().await else {
        return;
    };
    let state = state(pool, redis);

    let (status, content_type, body) =
        get(state.clone(), "/@nobody-here-at-all", Some(BROWSER_ACCEPT)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(content_type.starts_with("text/html"), "{content_type}");
    assert!(body.contains("<!DOCTYPE html>"), "{body}");
    assert!(!body.starts_with('{'), "{body}");

    let (_, _, without_accept) = get(state, "/@nobody-here-at-all", None).await;
    assert!(without_accept.contains("<!DOCTYPE html>"));
}

#[tokio::test]
async fn a_json_request_for_a_missing_record_gets_the_rack_status_message() {
    let Some((pool, redis)) = connect().await else {
        return;
    };
    let state = state(pool, redis);

    let (status, content_type, body) =
        get(state, "/@nobody-here-at-all", Some("application/json")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(
        content_type.starts_with("application/json"),
        "{content_type}"
    );
    assert_eq!(body, r#"{"error":"Not Found"}"#);
}

#[tokio::test]
async fn the_error_page_carries_the_content_security_policy_rails_adds() {
    let Some((pool, redis)) = connect().await else {
        return;
    };
    let state = state(pool, redis);

    let request = Request::builder()
        .method(Method::GET)
        .uri("/@nobody-here-at-all")
        .extension(axum::extract::ConnectInfo(std::net::SocketAddr::from((
            [127, 0, 0, 1],
            0,
        ))))
        .header("host", "example.test")
        .header("x-forwarded-proto", "https")
        .header(header::ACCEPT, BROWSER_ACCEPT);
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
    assert!(policy.contains("default-src 'none'"), "{policy}");
    assert!(policy.contains("'nonce-"), "{policy}");
}

/// Rails answers a path whose verb has no route, or a resource action the controller lacks, with
/// a 404. Axum's default is 405; `/admin/moderation_suggestions/new` once answered with it.
#[tokio::test]
async fn a_path_without_a_route_for_its_verb_is_not_found() {
    let Some((pool, redis)) = connect().await else {
        return;
    };
    let state = state(pool, redis);

    let (status, _, _) = get(
        state.clone(),
        "/admin/moderation_suggestions/new",
        Some(BROWSER_ACCEPT),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let response = mastodon::router(state)
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri("/about")
                .extension(axum::extract::ConnectInfo(std::net::SocketAddr::from((
                    [127, 0, 0, 1],
                    0,
                ))))
                .header("host", "example.test")
                .header("x-forwarded-proto", "https")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}
