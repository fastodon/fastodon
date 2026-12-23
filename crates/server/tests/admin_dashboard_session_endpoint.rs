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
        (
            "EMAIL_DOMAIN_ALLOWLIST".to_owned(),
            "example.test".to_owned(),
        ),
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

const AWAITING: Ids = Ids {
    account: 9_698_400_011,
    user: 9_698_400_012,
    role: 9_698_400_013,
    session: "awaiting-confirmation-session",
};

/// The page that waits for the e-mail confirmation asks with the session cookie, no token.
#[tokio::test]
async fn the_confirmation_check_answers_the_signed_up_session() {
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
    cleanup(&pool, AWAITING).await;
    seed(&pool, AWAITING, 0).await;
    sqlx::query("UPDATE users SET confirmed_at=NULL WHERE id=$1")
        .bind(AWAITING.user)
        .execute(&pool)
        .await
        .unwrap();
    let state = state(pool.clone(), redis, worker_redis);
    let (cookie, _) = signed_in(AWAITING);
    let check = |cookie| {
        send(
            &state,
            Method::GET,
            "/api/v1/emails/check_confirmation",
            cookie,
            &[],
            None,
        )
    };

    assert_eq!(
        check(Some(&cookie)).await,
        (StatusCode::OK, "false".to_owned())
    );
    sqlx::query("UPDATE users SET confirmed_at=now() WHERE id=$1")
        .bind(AWAITING.user)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        check(Some(&cookie)).await,
        (StatusCode::OK, "true".to_owned())
    );
    assert_eq!(check(None).await.0, StatusCode::UNAUTHORIZED);
    cleanup(&pool, AWAITING).await;
}

const CHALLENGED: Ids = Ids {
    account: 9_698_400_021,
    user: 9_698_400_022,
    role: 9_698_400_023,
    session: "challenged-session",
};

#[tokio::test]
async fn the_password_challenge_returns_to_the_challenged_page() {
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
    cleanup(&pool, CHALLENGED).await;
    seed(&pool, CHALLENGED, 0).await;
    let state = state(pool.clone(), redis, worker_redis);
    let (cookie, _) = signed_in(CHALLENGED);
    let (status, body) = send(
        &state,
        Method::GET,
        "/settings/two_factor_authentication/confirmation/new",
        Some(&cookie),
        &[],
        None,
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    assert!(
        body.contains(
            r#"value="https://example.test/settings/two_factor_authentication/confirmation/new" name="form_challenge[return_to]""#
        ),
        "{body}"
    );
    cleanup(&pool, CHALLENGED).await;
}

/// The mail jobs queued for one user, taken off the queue.
async fn mail_jobs(redis: &mut ConnectionManager, ids: Ids) -> Vec<String> {
    let queued: Vec<String> = redis::cmd("LRANGE")
        .arg("queue:mailers")
        .arg(0)
        .arg(-1)
        .query_async(redis)
        .await
        .unwrap();
    let mine: Vec<String> = queued
        .into_iter()
        .filter(|job| job.contains(&format!("gid://mastodon/User/{}\"", ids.user)))
        .collect();
    for job in &mine {
        let _: i64 = redis::cmd("LREM")
            .arg("queue:mailers")
            .arg(0)
            .arg(job)
            .query_async(redis)
            .await
            .unwrap();
    }
    mine
}

const PENDING_APPROVAL: Ids = Ids {
    account: 9_698_400_031,
    user: 9_698_400_032,
    role: 9_698_400_033,
    session: "pending-approval-session",
};

#[tokio::test]
async fn a_pending_user_changing_address_is_sent_both_mails() {
    let Some((pool, mut redis)) =
        crate::support::db::pg_and_redis("redis://127.0.0.1:6379/5").await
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
    cleanup(&pool, PENDING_APPROVAL).await;
    seed(&pool, PENDING_APPROVAL, 0).await;
    sqlx::query("UPDATE users SET approved=FALSE WHERE id=$1")
        .bind(PENDING_APPROVAL.user)
        .execute(&pool)
        .await
        .unwrap();
    mail_jobs(&mut redis, PENDING_APPROVAL).await;
    let state = state(pool.clone(), redis.clone(), worker_redis);
    let (cookie, token) = signed_in(PENDING_APPROVAL);
    let (status, _) = send(
        &state,
        Method::PUT,
        "/auth/setup",
        Some(&cookie),
        &[],
        Some(serde_json::json!({
            "authenticity_token": token,
            "user": {"email": "moved-pending@example.test"},
        })),
    )
    .await;

    assert_eq!(status, StatusCode::FOUND);
    let unconfirmed: Option<String> =
        sqlx::query_scalar("SELECT unconfirmed_email FROM users WHERE id=$1")
            .bind(PENDING_APPROVAL.user)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(unconfirmed.as_deref(), Some("moved-pending@example.test"));
    let jobs = mail_jobs(&mut redis, PENDING_APPROVAL).await;
    assert!(
        jobs.iter().any(|job| job.contains("\"email_changed\"")),
        "the old address hears of the change: {jobs:?}"
    );
    assert!(
        jobs.iter()
            .any(|job| job.contains("\"confirmation_instructions\"")),
        "the new address is asked to confirm: {jobs:?}"
    );
    cleanup(&pool, PENDING_APPROVAL).await;
}

const SETTINGS: Ids = Ids {
    account: 9_698_400_041,
    user: 9_698_400_042,
    role: 9_698_400_043,
    session: "account-settings-session",
};

#[tokio::test]
async fn changing_password_and_address_tells_the_owner() {
    let Some((pool, mut redis)) =
        crate::support::db::pg_and_redis("redis://127.0.0.1:6379/5").await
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
    cleanup(&pool, SETTINGS).await;
    seed(&pool, SETTINGS, 0).await;
    let digest = mastodon::vendor::devise::digest_detached("old-password-1", None, 4)
        .await
        .unwrap();
    sqlx::query("UPDATE users SET encrypted_password=$2 WHERE id=$1")
        .bind(SETTINGS.user)
        .bind(&digest)
        .execute(&pool)
        .await
        .unwrap();
    mail_jobs(&mut redis, SETTINGS).await;
    let state = state(pool.clone(), redis.clone(), worker_redis);
    let (cookie, token) = signed_in(SETTINGS);
    let (status, _) = send(
        &state,
        Method::PUT,
        "/auth",
        Some(&cookie),
        &[],
        Some(serde_json::json!({
            "authenticity_token": token,
            "user": {
                "email": "moved-settings@example.test",
                "password": "new-password-12",
                "password_confirmation": "new-password-12",
                "current_password": "old-password-1",
            },
        })),
    )
    .await;

    assert_eq!(status, StatusCode::FOUND);
    let jobs = mail_jobs(&mut redis, SETTINGS).await;
    for (action, why) in [
        ("password_change", "the owner is told of the new password"),
        ("email_changed", "the old address hears of the change"),
        (
            "confirmation_instructions",
            "the new address is asked to confirm",
        ),
    ] {
        assert!(
            jobs.iter()
                .any(|job| job.contains(&format!("\"{action}\""))),
            "{why}: {jobs:?}"
        );
    }
    cleanup(&pool, SETTINGS).await;
}

const MIGRATED: Ids = Ids {
    account: 9_698_400_051,
    user: 9_698_400_052,
    role: 9_698_400_053,
    session: "migrated-session",
};

/// `validate_migration_cooldown` adds to `:base`, and `shared/error_messages` lists base errors.
#[tokio::test]
async fn a_second_move_says_it_is_on_cooldown() {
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
    let _ = sqlx::query("DELETE FROM account_migrations WHERE account_id=$1")
        .bind(MIGRATED.account)
        .execute(&pool)
        .await;
    cleanup(&pool, MIGRATED).await;
    seed(&pool, MIGRATED, 0).await;
    let digest = mastodon::vendor::devise::digest_detached("migrated-password", None, 4)
        .await
        .unwrap();
    sqlx::query("UPDATE users SET encrypted_password=$2 WHERE id=$1")
        .bind(MIGRATED.user)
        .bind(&digest)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO account_migrations (account_id,acct,followers_count,created_at,updated_at) \
         VALUES ($1,'elsewhere@example.org',0,now(),now())",
    )
    .bind(MIGRATED.account)
    .execute(&pool)
    .await
    .unwrap();
    let state = state(pool.clone(), redis, worker_redis);
    let (cookie, token) = signed_in(MIGRATED);
    let (status, body) = send(
        &state,
        Method::POST,
        "/settings/migration",
        Some(&cookie),
        &[],
        Some(serde_json::json!({
            "authenticity_token": token,
            "account_migration": {
                "acct": "migrated_session",
                "current_password": "migrated-password",
            },
        })),
    )
    .await;

    let _ = sqlx::query("DELETE FROM account_migrations WHERE account_id=$1")
        .bind(MIGRATED.account)
        .execute(&pool)
        .await;
    cleanup(&pool, MIGRATED).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        body.contains("<strong>You are on cooldown</strong>"),
        "{body}"
    );
}
