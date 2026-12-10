use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use mastodon::config::{Env, RailsEnv};
use mastodon::{AppState, AppStateData};
use redis::aio::ConnectionManager;
use sqlx::PgPool;
use tower::ServiceExt;

const SECRET: &str = "request-forgery-protection-secret";

async fn connect() -> Option<(PgPool, ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379/5").await
}

fn state(pool: PgPool, redis: ConnectionManager) -> AppState {
    let env = Env::from([
        ("RAILS_ENV".to_owned(), "production".to_owned()),
        ("LOCAL_DOMAIN".to_owned(), "example.test".to_owned()),
        ("WEB_DOMAIN".to_owned(), "web.example.test".to_owned()),
        ("SECRET_KEY_BASE".to_owned(), SECRET.to_owned()),
    ]);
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
        request: mastodon::app::lib::request::Environment::resolve(&env, RailsEnv::Production)
            .unwrap(),
        runtime: std::sync::Arc::new(
            mastodon::app::services::activitypub_context::Runtime::resolve(
                &env,
                RailsEnv::Production,
                mastodon::app::lib::request::Environment::resolve(&env, RailsEnv::Production)
                    .unwrap(),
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

fn session_with_csrf() -> (String, String) {
    use mastodon::support::action_dispatch::session::Session;
    use mastodon::vendor::request_forgery_protection as csrf;

    let real = csrf::generate_csrf_token();
    let mut session = Session::load(None, SECRET, chrono::Utc::now());
    session.ensure_id();
    session.set(csrf::SESSION_KEY, serde_json::Value::String(real.clone()));
    let cookie = session
        .to_cookie(SECRET, true, chrono::Utc::now())
        .expect("a session cookie");
    let name = cookie.split(';').next().unwrap_or_default().to_owned();
    let token = csrf::form_authenticity_token(&csrf::decode_csrf_token(&real).unwrap());
    (name, token)
}

async fn post(
    router: axum::Router,
    uri: &str,
    body: String,
    cookie: Option<&str>,
) -> axum::response::Response {
    let mut request = Request::builder()
        .method(Method::POST)
        .uri(uri)
        .header(header::HOST, "example.test")
        .extension(axum::extract::ConnectInfo(std::net::SocketAddr::from((
            [127, 0, 0, 1],
            0,
        ))))
        .header("x-forwarded-proto", "https")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, cookie);
    }
    router
        .oneshot(request.body(Body::from(body)).unwrap())
        .await
        .unwrap()
}

#[tokio::test]
async fn html_post_endpoints_reject_a_missing_or_wrong_authenticity_token() {
    let Some((pool, redis)) = connect().await else {
        return;
    };
    let state = state(pool, redis);

    let missing = post(
        mastodon::router(state.clone()),
        "/filters",
        String::new(),
        None,
    )
    .await;
    assert_eq!(missing.status(), StatusCode::UNPROCESSABLE_ENTITY);

    let (cookie, token) = session_with_csrf();

    let wrong = post(
        mastodon::router(state.clone()),
        "/filters",
        "authenticity_token=nope".to_owned(),
        Some(&cookie),
    )
    .await;
    assert_eq!(wrong.status(), StatusCode::UNPROCESSABLE_ENTITY);

    let accepted = post(
        mastodon::router(state.clone()),
        "/filters",
        format!(
            "authenticity_token={}",
            mastodon::vendor::action_view::url_encode(&token)
        ),
        Some(&cookie),
    )
    .await;
    assert_ne!(accepted.status(), StatusCode::UNPROCESSABLE_ENTITY);

    let oauth = post(
        mastodon::router(state.clone()),
        "/oauth/token",
        "grant_type=client_credentials".to_owned(),
        None,
    )
    .await;
    assert_eq!(oauth.status(), StatusCode::UNAUTHORIZED);

    let missing_grant = post(
        mastodon::router(state.clone()),
        "/oauth/token",
        "client_id=unknown&client_secret=unknown".to_owned(),
        None,
    )
    .await;
    assert_eq!(missing_grant.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        missing_grant
            .headers()
            .get("www-authenticate")
            .and_then(|value| value.to_str().ok()),
        Some("Bearer realm=\"Doorkeeper\", error=\"invalid_request\", error_description=\"Missing required parameter: grant_type.\"")
    );

    let api = post(
        mastodon::router(state),
        "/api/v1/statuses",
        "status=hello".to_owned(),
        None,
    )
    .await;
    assert_eq!(api.status(), StatusCode::UNAUTHORIZED);
}

/// A form with a file field posts `multipart/form-data`, and its token is one of the parts. The
/// check once read only url-encoded bodies, so every upload form (profile, branding, custom
/// emoji, imports) was refused with 422.
#[tokio::test]
async fn a_multipart_form_carries_its_token_in_a_part() {
    let Some((pool, redis)) = connect().await else {
        return;
    };
    let state = state(pool, redis);
    let (cookie, token) = session_with_csrf();

    let multipart = |token: &str| {
        let boundary = "fastodon-csrf-boundary";
        let body = format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"_method\"\r\n\r\npatch\r\n\
             --{boundary}\r\nContent-Disposition: form-data; name=\"authenticity_token\"\r\n\r\n{token}\r\n\
             --{boundary}\r\nContent-Disposition: form-data; name=\"form_admin_settings[site_title]\"\r\n\r\nTitle\r\n\
             --{boundary}\r\nContent-Disposition: form-data; name=\"form_admin_settings[mascot]\"; filename=\"\"\r\n\
             Content-Type: application/octet-stream\r\n\r\n\r\n\
             --{boundary}--\r\n"
        );
        Request::builder()
            .method(Method::POST)
            .uri("/admin/settings/branding")
            .header(header::HOST, "example.test")
            .header("x-forwarded-proto", "https")
            .header(header::COOKIE, cookie.as_str())
            .header(
                header::CONTENT_TYPE,
                format!("multipart/form-data; boundary={boundary}"),
            )
            .extension(axum::extract::ConnectInfo(std::net::SocketAddr::from((
                [127, 0, 0, 1],
                0,
            ))))
            .body(Body::from(body))
            .unwrap()
    };

    let wrong = mastodon::router(state.clone())
        .oneshot(multipart("nope"))
        .await
        .unwrap();
    assert_eq!(wrong.status(), StatusCode::UNPROCESSABLE_ENTITY);

    let accepted = mastodon::router(state)
        .oneshot(multipart(&token))
        .await
        .unwrap();
    assert_ne!(accepted.status(), StatusCode::UNPROCESSABLE_ENTITY);
}
