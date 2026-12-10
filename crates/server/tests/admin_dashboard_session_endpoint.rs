use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use chrono::{Duration, Utc};
use mastodon::config::{Env, RailsEnv};
use mastodon::models::user_role::Privilege;
use mastodon::{AppState, AppStateData};
use redis::aio::ConnectionManager;
use sqlx::PgPool;
use tower::ServiceExt;

const SECRET: &str = "admin-dashboard-session-secret";

/// The rows one test signs in with; each test has its own, so they can run in parallel.
#[derive(Clone, Copy)]
struct Ids {
    account: i64,
    user: i64,
    role: i64,
    session: &'static str,
}

const DASHBOARD: Ids = Ids {
    account: 9_698_400_001,
    user: 9_698_400_002,
    role: 9_698_400_003,
    session: "admin-dashboard-session",
};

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

/// A request signed in with the session cookie only, as the dashboard's `api(false)` sends it.
async fn send(
    state: &AppState,
    method: Method,
    uri: &str,
    cookie: Option<&str>,
    extra: &[(&str, &str)],
    json: Option<serde_json::Value>,
) -> (StatusCode, String) {
    let mut request = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::HOST, "example.test")
        .header("x-forwarded-proto", "https")
        .extension(axum::extract::ConnectInfo(std::net::SocketAddr::from((
            [127, 0, 0, 1],
            0,
        ))));
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, cookie);
    }
    for (name, value) in extra {
        request = request.header(*name, *value);
    }
    let body = match json {
        Some(json) => {
            request = request.header(header::CONTENT_TYPE, "application/json");
            Body::from(json.to_string())
        }
        None => Body::empty(),
    };
    let response = mastodon::router(state.clone())
        .oneshot(request.body(body).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    (status, String::from_utf8_lossy(&bytes).into_owned())
}

#[tokio::test]
async fn the_dashboard_api_signs_in_with_the_session_and_its_csrf_token() {
    let Some((pool, redis)) = crate::support::db::pg_and_redis("redis://127.0.0.1:6379/5").await
    else {
        return;
    };
    let Some(worker_redis) = crate::support::db::redis_from(
        "TEST_ADMIN_DASHBOARD_REDIS_URL",
        "redis://127.0.0.1:6379/12",
    )
    .await
    else {
        return;
    };
    cleanup(&pool, DASHBOARD).await;
    seed(&pool, DASHBOARD, Privilege::ViewDashboard.bit()).await;
    let state = state(pool.clone(), redis, worker_redis);
    let (cookie, token) = signed_in(DASHBOARD);
    let measures = || {
        Some(serde_json::json!({
            "keys": ["new_users"],
            "start_at": "2026-11-09",
            "end_at": "2026-12-09",
        }))
    };

    // Reads need no token at all.
    let (status, body) = send(
        &state,
        Method::GET,
        "/api/v1/admin/trends/tags?limit=7",
        Some(&cookie),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    // The dashboard's counters: a POST with the session cookie and the page's CSRF token.
    let (status, body) = send(
        &state,
        Method::POST,
        "/api/v1/admin/measures",
        Some(&cookie),
        &[("x-csrf-token", &token)],
        measures(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let document: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(document[0]["key"], "new_users", "{body}");

    // Without a valid token, or from another origin, the session is null: no user, so refused.
    for extra in [
        vec![],
        vec![("x-csrf-token", "forged")],
        vec![
            ("x-csrf-token", token.as_str()),
            ("origin", "https://evil.example"),
        ],
    ] {
        let (status, body) = send(
            &state,
            Method::POST,
            "/api/v1/admin/measures",
            Some(&cookie),
            &extra,
            measures(),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{extra:?}: {body}");
    }

    // No session, no user.
    let (status, _) = send(
        &state,
        Method::GET,
        "/api/v1/admin/trends/tags?limit=7",
        None,
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    cleanup(&pool, DASHBOARD).await;
}
