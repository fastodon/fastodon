use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use mastodon::config::{Env, RailsEnv};
use mastodon::{AppState, AppStateData};
use sqlx::PgPool;
use tower::ServiceExt;

const ACCOUNT: i64 = 9_698_600_001;
const USER: i64 = 9_698_600_002;
const APPLICATION: i64 = 9_698_600_003;
const TOKEN: i64 = 9_698_600_004;
const REMOTE: i64 = 9_698_600_011;
const REMOTE_STATUS: i64 = 9_698_600_012;
const BEARER: &str = "federated-requests-endpoint-token";

fn env() -> Env {
    Env::from([
        ("RAILS_ENV".to_owned(), "production".to_owned()),
        ("LOCAL_DOMAIN".to_owned(), "example.test".to_owned()),
        (
            "SECRET_KEY_BASE".to_owned(),
            "quote-request-endpoint-secret".to_owned(),
        ),
    ])
}

fn state(pool: PgPool, redis: redis::aio::ConnectionManager) -> AppState {
    let env = env();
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
    for (sql, id) in [
        ("DELETE FROM quotes WHERE account_id=$1", ACCOUNT),
        ("DELETE FROM reports WHERE account_id=$1", ACCOUNT),
        ("DELETE FROM statuses WHERE account_id=$1", ACCOUNT),
        ("DELETE FROM statuses WHERE id=$1", REMOTE_STATUS),
        ("DELETE FROM oauth_access_tokens WHERE id=$1", TOKEN),
        ("DELETE FROM oauth_applications WHERE id=$1", APPLICATION),
        ("DELETE FROM users WHERE id=$1", USER),
        ("DELETE FROM accounts WHERE id=$1", ACCOUNT),
        ("DELETE FROM accounts WHERE id=$1", REMOTE),
    ] {
        let _ = sqlx::query(sql).bind(id).execute(pool).await;
    }
}

async fn seed(pool: &PgPool) {
    for (sql, binds) in [
        (
            "INSERT INTO accounts (id,username,created_at,updated_at) \
             VALUES ($1,'quoterequestlocal',now(),now())",
            vec![ACCOUNT],
        ),
        (
            "INSERT INTO accounts (id,username,domain,uri,url,inbox_url,protocol,created_at,updated_at) \
             VALUES ($1,'quoted','remote.example','https://remote.example/users/quoted',\
                     'https://remote.example/@quoted','https://remote.example/users/quoted/inbox',\
                     1,now(),now())",
            vec![REMOTE],
        ),
        (
            "INSERT INTO statuses (id,account_id,uri,url,text,local,visibility,\
             quote_approval_policy,created_at,updated_at) \
             VALUES ($1,$2,'https://remote.example/users/quoted/statuses/1',\
                     'https://remote.example/@quoted/1','quote me',FALSE,0,131072,now(),now())",
            vec![REMOTE_STATUS, REMOTE],
        ),
        (
            "INSERT INTO users (id,account_id,email,encrypted_password,confirmed_at,\
             current_sign_in_at,approved,created_at,updated_at) \
             VALUES ($1,$2,'quote-request-endpoint@example.test','hash',now(),now(),TRUE,now(),now())",
            vec![USER, ACCOUNT],
        ),
        (
            "INSERT INTO oauth_applications \
             (id,name,uid,secret,redirect_uri,scopes,superapp,confidential,created_at,updated_at) \
             VALUES ($1,'quote request client','quote-request-client','secret',\
                     'urn:ietf:wg:oauth:2.0:oob','read write',FALSE,TRUE,now(),now())",
            vec![APPLICATION],
        ),
    ] {
        let mut query = sqlx::query(sql);
        for bind in binds {
            query = query.bind(bind);
        }
        query.execute(pool).await.unwrap();
    }
    sqlx::query(
        "INSERT INTO oauth_access_tokens \
         (id,application_id,resource_owner_id,token,scopes,created_at) \
         VALUES ($1,$2,$3,$4,'read write',now())",
    )
    .bind(TOKEN)
    .bind(APPLICATION)
    .bind(USER)
    .bind(BEARER)
    .execute(pool)
    .await
    .unwrap();
}

async fn post(state: &AppState, uri: &str, json: serde_json::Value) -> (StatusCode, String) {
    let request = Request::builder()
        .method(Method::POST)
        .uri(uri)
        .header(header::HOST, "example.test")
        .header("x-forwarded-proto", "https")
        .header(header::AUTHORIZATION, format!("Bearer {BEARER}"))
        .header(header::CONTENT_TYPE, "application/json")
        .extension(axum::extract::ConnectInfo(std::net::SocketAddr::from((
            [127, 0, 0, 1],
            0,
        ))))
        .body(Body::from(json.to_string()))
        .unwrap();
    let response = mastodon::router(state.clone())
        .oneshot(request)
        .await
        .unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    (status, String::from_utf8_lossy(&bytes).into_owned())
}

/// Quoting a remote post asks its author with a `QuoteRequest`, whose id the `Accept` answers.
/// The quote was once saved without that id, so the request could not be sent and the quote
/// stayed pending.
#[tokio::test]
async fn quoting_a_remote_post_names_its_quote_request() {
    let Some((pool, mut redis)) =
        crate::support::db::pg_and_redis("redis://127.0.0.1:6379/5").await
    else {
        return;
    };
    cleanup(&pool).await;
    seed(&pool).await;
    let state = state(pool.clone(), redis.clone());
    let (status, body) = post(
        &state,
        "/api/v1/statuses",
        serde_json::json!({"status": "quoting", "quoted_status_id": REMOTE_STATUS.to_string()}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let (quote_id, activity_uri): (i64, Option<String>) =
        sqlx::query_as("SELECT id, activity_uri FROM quotes WHERE account_id=$1")
            .bind(ACCOUNT)
            .fetch_one(&pool)
            .await
            .unwrap();
    let renderer =
        mastodon::app::lib::inline_renderer::Renderer::resolve(&env(), RailsEnv::Production);
    let request = mastodon::app::serializers::ap_hydrate::quote_request(
        &pool,
        &mut redis,
        &renderer,
        quote_id,
        chrono::Utc::now(),
    )
    .await
    .unwrap()
    .map(|(doc, _)| mastodon::app::serializers::ap_serializer::render(&doc));
    cleanup(&pool).await;

    let activity_uri = activity_uri.expect("the quote names its QuoteRequest");
    let (account_uri, uuid) = activity_uri.split_once("/quote_requests/").unwrap();
    assert!(
        account_uri.starts_with("https://example.test/"),
        "{activity_uri}"
    );
    assert_eq!(uuid.len(), 36, "{activity_uri}");
    assert_eq!(
        request.as_ref().map(|request| &request["id"]),
        Some(&serde_json::Value::String(activity_uri.clone()))
    );
}

/// A report sent with `forward` goes to the reported account's own server when no domains are
/// named. Named or not, the domains once defaulted to none, so nothing was ever forwarded.
#[tokio::test]
async fn a_forwarded_report_goes_to_the_reported_accounts_server() {
    let Some((pool, mut redis)) =
        crate::support::db::pg_and_redis("redis://127.0.0.1:6379/5").await
    else {
        return;
    };
    cleanup(&pool).await;
    seed(&pool).await;
    let state = state(pool.clone(), redis.clone());
    let (status, body) = post(
        &state,
        "/api/v1/reports",
        serde_json::json!({
            "account_id": REMOTE.to_string(),
            "status_ids": [REMOTE_STATUS.to_string()],
            "comment": "federated-requests-endpoint report",
            "forward": true,
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let forwarded: bool = sqlx::query_scalar("SELECT forwarded FROM reports WHERE account_id=$1")
        .bind(ACCOUNT)
        .fetch_one(&pool)
        .await
        .unwrap();
    let queued: Vec<String> = redis::cmd("LRANGE")
        .arg("queue:push")
        .arg(0)
        .arg(-1)
        .query_async(&mut redis)
        .await
        .unwrap();
    let delivery = queued.into_iter().find(|job| {
        job.contains("federated-requests-endpoint report")
            && job.contains("https://remote.example/users/quoted/inbox")
    });
    if let Some(job) = &delivery {
        let _: i64 = redis::cmd("LREM")
            .arg("queue:push")
            .arg(0)
            .arg(job)
            .query_async(&mut redis)
            .await
            .unwrap();
    }
    cleanup(&pool).await;

    assert!(forwarded);
    assert!(
        delivery.is_some(),
        "the Flag is delivered to the reported account's inbox"
    );
}
