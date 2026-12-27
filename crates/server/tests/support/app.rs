use mastodon::config::{Env, RailsEnv};
use mastodon::{AppState, AppStateData};
use redis::aio::ConnectionManager;
use sqlx::PgPool;

/// The Vite manifest a public page needs.
pub const PAGE_MANIFEST: &str = r#"{
    "themes/default.css":{"file":"assets/default.css","name":"themes/default","isEntry":true},
    "entrypoints/common.ts":{"file":"assets/common.js"},
    "entrypoints/public.tsx":{"file":"assets/public.js"},
    "styles/entrypoints/inert.scss":{"file":"assets/inert.css"},
    "locales/en.json":{"file":"assets/en.json"}
}"#;

/// The Vite manifest an admin page needs.
pub const ADMIN_MANIFEST: &str = r#"{
    "themes/default.css":{"file":"assets/default.css","name":"themes/default","isEntry":true},
    "entrypoints/common.ts":{"file":"assets/common.js"},
    "entrypoints/public.tsx":{"file":"assets/public.js"},
    "entrypoints/admin.tsx":{"file":"assets/admin.js"},
    "styles/entrypoints/inert.scss":{"file":"assets/inert.css"},
    "locales/en.json":{"file":"assets/en.json"}
}"#;

/// An `AppState` over the test database and Redis, configured by `env` and a Vite manifest.
pub fn state(
    pool: PgPool,
    redis: ConnectionManager,
    worker_redis: ConnectionManager,
    env: Env,
    rails_env: RailsEnv,
    manifest: &str,
) -> AppState {
    let vite_config = mastodon::vendor::vite_ruby::Config::resolve(
        &Env::new(),
        rails_env,
        env!("CARGO_MANIFEST_DIR"),
    );
    let vite_manifest = mastodon::vendor::vite_ruby::Manifest::load(&vite_config, &[manifest]);
    let request = mastodon::app::lib::request::Environment::resolve(&env, rails_env).unwrap();
    AppState::new(AppStateData {
        database: mastodon::app::helpers::database_helper::Database::new(pool, None),
        worker_redis,
        redis,
        env: env.clone(),
        request: request.clone(),
        runtime: std::sync::Arc::new(
            mastodon::app::services::activitypub_context::Runtime::resolve(
                &env, rails_env, request,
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
