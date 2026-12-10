use axum::body::Body;
use axum::http::{header, Method, Request};
use mastodon::config::{Env, RailsEnv};
use mastodon::{AppState, AppStateData};
use redis::aio::ConnectionManager;
use sqlx::PgPool;
use tower::ServiceExt;

const SECRET: &str = "request-locale-endpoint-secret";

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

async fn body_of(state: AppState, uri: &str, accept_language: Option<&str>) -> String {
    let mut request = Request::builder()
        .method(Method::GET)
        .uri(uri)
        .extension(axum::extract::ConnectInfo(std::net::SocketAddr::from((
            [127, 0, 0, 1],
            0,
        ))))
        .header("host", "example.test")
        .header("x-forwarded-proto", "https");
    if let Some(value) = accept_language {
        request = request.header(header::ACCEPT_LANGUAGE, value);
    }
    let response = mastodon::router(state)
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    String::from_utf8_lossy(&bytes).into_owned()
}

#[tokio::test]
async fn the_sign_in_page_follows_the_lang_param_then_the_accept_language_header() {
    let Some((pool, redis)) = connect().await else {
        return;
    };
    let state = state(pool, redis);

    assert!(body_of(state.clone(), "/auth/sign_in", None)
        .await
        .contains("Log in"));
    assert!(body_of(state.clone(), "/auth/sign_in", Some("fr"))
        .await
        .contains("Se connecter"));
    assert!(body_of(state, "/auth/sign_in?lang=de", Some("fr"))
        .await
        .contains("Anmelden"));
}
