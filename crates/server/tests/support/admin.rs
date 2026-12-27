//! The signed-in admin harness the admin endpoint tests share.

use chrono::{Duration, Utc};
use mastodon::config::{Env, RailsEnv};
use mastodon::AppState;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

/// The rows one test signs in with; each test has its own, so they can run in parallel.
#[derive(Clone, Copy)]
pub struct Ids {
    pub account: i64,
    pub user: i64,
    pub role: i64,
    pub session: &'static str,
}

pub async fn cleanup(pool: &PgPool, ids: Ids) {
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

pub async fn seed(pool: &PgPool, ids: Ids, privileges: i64) {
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

/// An admin `AppState`: production, `example.test`, with the admin entrypoints in the manifest.
pub fn state(
    pool: PgPool,
    redis: ConnectionManager,
    worker_redis: ConnectionManager,
    secret: &str,
) -> AppState {
    let env = Env::from([
        ("RAILS_ENV".to_owned(), "production".to_owned()),
        ("LOCAL_DOMAIN".to_owned(), "example.test".to_owned()),
        ("SECRET_KEY_BASE".to_owned(), secret.to_owned()),
    ]);
    crate::support::app::state(
        pool,
        redis,
        worker_redis,
        env,
        RailsEnv::Production,
        crate::support::app::ADMIN_MANIFEST,
    )
}

/// The signed-in session cookie and a Rails session holding a CSRF token, with that token.
pub fn signed_in(ids: Ids, secret: &str) -> (String, String) {
    use mastodon::support::action_dispatch::session::Session;
    use mastodon::vendor::request_forgery_protection as csrf;

    let signed = mastodon::app::controllers::application_controller::signed_session_cookie(
        ids.session,
        secret,
        Utc::now() + Duration::days(1),
        true,
    );
    let real = csrf::generate_csrf_token();
    let mut rails = Session::load(None, secret, Utc::now());
    rails.ensure_id();
    rails.set(csrf::SESSION_KEY, serde_json::Value::String(real.clone()));
    let rails = rails
        .to_cookie(secret, true, Utc::now())
        .expect("a session cookie");
    let pair = |cookie: &str| cookie.split(';').next().unwrap_or_default().to_owned();
    let token = csrf::form_authenticity_token(&csrf::decode_csrf_token(&real).unwrap());
    (format!("{}; {}", pair(&signed), pair(&rails)), token)
}
