use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use chrono::{Duration, Utc};
use mastodon::config::{Env, RailsEnv};
use mastodon::models::user_role::Privilege;
use mastodon::{AppState, AppStateData};
use redis::aio::ConnectionManager;
use sqlx::PgPool;
use tower::ServiceExt;

const SECRET: &str = "admin-custom-emojis-batch-secret";

/// The rows one test signs in with; each test has its own, so they can run in parallel.
#[derive(Clone, Copy)]
struct Ids {
    account: i64,
    user: i64,
    role: i64,
    session: &'static str,
}

const ADMIN: Ids = Ids {
    account: 9_698_700_001,
    user: 9_698_700_002,
    role: 9_698_700_003,
    session: "admin-custom-emojis-batch",
};
const EMOJI: i64 = 9_698_700_010;

async fn cleanup(pool: &PgPool, ids: Ids) {
    for sql in [
        "DELETE FROM session_activations WHERE user_id=$1",
        "DELETE FROM users WHERE id=$1",
    ] {
        let _ = sqlx::query(sql).bind(ids.user).execute(pool).await;
    }
    let _ = sqlx::query("DELETE FROM accounts WHERE id=$1")
        .bind(ids.account)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM user_roles WHERE id=$1")
        .bind(ids.role)
        .execute(pool)
        .await;
}

async fn seed(pool: &PgPool, ids: Ids, privileges: i64) {
    sqlx::query(
        "INSERT INTO user_roles (id,name,permissions,position,created_at,updated_at) \
         VALUES ($1,$2,$3,1,now(),now())",
    )
    .bind(ids.role)
    .bind(ids.session)
    .bind(privileges)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO accounts (id,username,created_at,updated_at) VALUES ($1,$2,now(),now())",
    )
    .bind(ids.account)
    .bind(ids.session.replace('-', "_"))
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO users (id,account_id,email,encrypted_password,confirmed_at,approved,\
         current_sign_in_at,role_id,created_at,updated_at) \
         VALUES ($1,$2,$3,'hash',now(),TRUE,now(),$4,now(),now())",
    )
    .bind(ids.user)
    .bind(ids.account)
    .bind(format!("{}@example.test", ids.session))
    .bind(ids.role)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO session_activations (session_id,user_id,ip,created_at,updated_at) \
         VALUES ($1,$2,'127.0.0.1',now(),now())",
    )
    .bind(ids.session)
    .bind(ids.user)
    .execute(pool)
    .await
    .unwrap();
}

fn state(pool: PgPool, redis: ConnectionManager, worker_redis: ConnectionManager) -> AppState {
    let env = Env::from([
        ("RAILS_ENV".to_owned(), "production".to_owned()),
        ("LOCAL_DOMAIN".to_owned(), "example.test".to_owned()),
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
            "entrypoints/admin.tsx":{"file":"assets/admin.js"},
            "styles/entrypoints/inert.scss":{"file":"assets/inert.css"},
            "locales/en.json":{"file":"assets/en.json"}
        }"#],
    );
    let request =
        || mastodon::app::lib::request::Environment::resolve(&env, RailsEnv::Production).unwrap();
    AppState::new(AppStateData {
        database: mastodon::app::helpers::database_helper::Database::new(pool, None),
        worker_redis,
        redis,
        env: env.clone(),
        request: request(),
        runtime: std::sync::Arc::new(
            mastodon::app::services::activitypub_context::Runtime::resolve(
                &env,
                RailsEnv::Production,
                request(),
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

/// The signed-in session cookie and a Rails session holding a CSRF token, with that token.
fn signed_in(ids: Ids) -> (String, String) {
    use mastodon::support::action_dispatch::session::Session;
    use mastodon::vendor::request_forgery_protection as csrf;

    let signed = mastodon::app::controllers::application_controller::signed_session_cookie(
        ids.session,
        SECRET,
        Utc::now() + Duration::days(1),
        true,
    );
    let real = csrf::generate_csrf_token();
    let mut rails = Session::load(None, SECRET, Utc::now());
    rails.ensure_id();
    rails.set(csrf::SESSION_KEY, serde_json::Value::String(real.clone()));
    let rails = rails
        .to_cookie(SECRET, true, Utc::now())
        .expect("a session cookie");
    let pair = |cookie: &str| cookie.split(';').next().unwrap_or_default().to_owned();
    let token = csrf::form_authenticity_token(&csrf::decode_csrf_token(&real).unwrap());
    (format!("{}; {}", pair(&signed), pair(&rails)), token)
}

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
    let state = state(pool.clone(), redis, worker_redis);
    let (cookie, token) = signed_in(ADMIN);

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
