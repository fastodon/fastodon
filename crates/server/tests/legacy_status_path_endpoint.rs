use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use mastodon::config::{Env, RailsEnv};
use mastodon::{AppState, AppStateData};
use sqlx::PgPool;
use tower::ServiceExt;

const ACCOUNT: i64 = 9_698_900_001;
const STATUS: i64 = 9_698_900_002;
const USER: i64 = 9_698_900_003;
const USERNAME: &str = "legacystatuspath";

fn state(pool: PgPool, redis: redis::aio::ConnectionManager) -> AppState {
    let env = Env::from([
        ("RAILS_ENV".to_owned(), "production".to_owned()),
        ("LOCAL_DOMAIN".to_owned(), "example.test".to_owned()),
        (
            "SECRET_KEY_BASE".to_owned(),
            "legacy-status-path-secret".to_owned(),
        ),
    ]);
    let vite_config = mastodon::vendor::vite_ruby::Config::resolve(
        &Env::new(),
        RailsEnv::Production,
        env!("CARGO_MANIFEST_DIR"),
    );
    let vite_manifest = mastodon::vendor::vite_ruby::Manifest::load(&vite_config, &["{}"]);
    let request =
        mastodon::app::lib::request::Environment::resolve(&env, RailsEnv::Production).unwrap();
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

async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM statuses WHERE id=$1")
        .bind(STATUS)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id=$1")
        .bind(USER)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM keypairs WHERE account_id=$1")
        .bind(ACCOUNT)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id=$1")
        .bind(ACCOUNT)
        .execute(pool)
        .await;
}

async fn seed(pool: &PgPool) {
    let (private_key, public_key) = mastodon::models::account::generate_keys().unwrap();
    sqlx::query(
        "INSERT INTO accounts (id,username,created_at,updated_at) VALUES ($1,$2,now(),now())",
    )
    .bind(ACCOUNT)
    .bind(USERNAME)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO keypairs \
         (account_id,local_fragment,public_key,private_key,revoked,type,created_at,updated_at) \
         VALUES ($1,'#main-key',$2,$3,FALSE,0,now(),now())",
    )
    .bind(ACCOUNT)
    .bind(public_key)
    .bind(private_key)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO users (id,account_id,email,encrypted_password,confirmed_at,\
         approved,created_at,updated_at) \
         VALUES ($1,$2,'legacy-status-path@example.test','hash',now(),TRUE,now(),now())",
    )
    .bind(USER)
    .bind(ACCOUNT)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO statuses (id,account_id,text,visibility,local,created_at,updated_at) \
         VALUES ($1,$2,'legacy path',0,TRUE,now(),now())",
    )
    .bind(STATUS)
    .bind(ACCOUNT)
    .execute(pool)
    .await
    .unwrap();
}

async fn get(state: &AppState, accept: &str) -> (StatusCode, Option<String>, String) {
    let request = Request::builder()
        .uri(format!("/users/{USERNAME}/statuses/{STATUS}"))
        .header(header::HOST, "example.test")
        .header("x-forwarded-proto", "https")
        .header(header::ACCEPT, accept)
        .extension(axum::extract::ConnectInfo(std::net::SocketAddr::from((
            [127, 0, 0, 1],
            0,
        ))))
        .body(Body::empty())
        .unwrap();
    let response = mastodon::router(state.clone())
        .oneshot(request)
        .await
        .unwrap();
    let status = response.status();
    let location = response
        .headers()
        .get(header::LOCATION)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    (
        status,
        location,
        String::from_utf8_lossy(&bytes).into_owned(),
    )
}

/// Upstream sends `/users/:username/statuses/:id` to the short path only when
/// `req.format.nil? || req.format.html?`; other servers fetch the Note at that URL, its id. The
/// port once redirected every request, so a fetch of a post's id got a 301 to an HTML page.
#[tokio::test]
async fn a_status_id_serves_activitypub_and_redirects_only_pages() {
    let Some((pool, redis)) = crate::support::db::pg_and_redis("redis://127.0.0.1:6379/5").await
    else {
        return;
    };
    cleanup(&pool).await;
    seed(&pool).await;
    let state = state(pool.clone(), redis);

    let (status, _, body) = get(&state, "application/activity+json").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let note: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(note["type"], "Note", "{body}");

    let (status, location, _) = get(&state, "text/html").await;
    assert_eq!(status, StatusCode::MOVED_PERMANENTLY);
    assert_eq!(
        location.as_deref(),
        Some(format!("/@{USERNAME}/{STATUS}").as_str())
    );

    cleanup(&pool).await;
}
