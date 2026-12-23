use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use mastodon::config::{Env, RailsEnv};
use mastodon::{AppState, AppStateData};
use sqlx::PgPool;
use tower::ServiceExt;

const ACCOUNT: i64 = 9_698_700_001;
const USER: i64 = 9_698_700_002;
const APPLICATION: i64 = 9_698_700_003;
const TOKEN: i64 = 9_698_700_004;
const KEPT: i64 = 9_698_700_011;
const DISCARDED: i64 = 9_698_700_012;
const BEARER: &str = "webhook-triggers-endpoint-token";
const HOOK_URL: &str = "https://wh-triggers.example.com/hook";

fn env() -> Env {
    Env::from([
        ("RAILS_ENV".to_owned(), "production".to_owned()),
        ("LOCAL_DOMAIN".to_owned(), "example.test".to_owned()),
        (
            "SECRET_KEY_BASE".to_owned(),
            "webhook-triggers-endpoint-secret".to_owned(),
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
    let _ = sqlx::query("DELETE FROM webhooks WHERE url = $1")
        .bind(HOOK_URL)
        .execute(pool)
        .await;
    for (sql, id) in [
        ("DELETE FROM status_edits WHERE account_id=$1", ACCOUNT),
        ("DELETE FROM statuses WHERE account_id=$1", ACCOUNT),
        ("DELETE FROM oauth_access_tokens WHERE id=$1", TOKEN),
        ("DELETE FROM oauth_applications WHERE id=$1", APPLICATION),
        ("DELETE FROM users WHERE id=$1", USER),
        ("DELETE FROM accounts WHERE id=$1", ACCOUNT),
    ] {
        let _ = sqlx::query(sql).bind(id).execute(pool).await;
    }
}

async fn seed(pool: &PgPool) {
    for (sql, binds) in [
        (
            "INSERT INTO accounts (id,username,created_at,updated_at) \
             VALUES ($1,'webhooktriggers',now(),now())",
            vec![ACCOUNT],
        ),
        (
            "INSERT INTO users (id,account_id,email,encrypted_password,confirmed_at,\
             current_sign_in_at,approved,created_at,updated_at) \
             VALUES ($1,$2,'webhook-triggers@example.test','hash',now(),now(),TRUE,now(),now())",
            vec![USER, ACCOUNT],
        ),
        (
            "INSERT INTO oauth_applications \
             (id,name,uid,secret,redirect_uri,scopes,superapp,confidential,created_at,updated_at) \
             VALUES ($1,'webhook triggers client','webhook-triggers-client','secret',\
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

async fn send(
    state: &AppState,
    method: Method,
    uri: &str,
    json: serde_json::Value,
) -> (StatusCode, String) {
    let request = Request::builder()
        .method(method)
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

/// Takes the queued jobs that `wanted` picks out of `queue`.
async fn take_jobs(
    redis: &mut redis::aio::ConnectionManager,
    queue: &str,
    wanted: impl Fn(&serde_json::Value) -> bool,
) -> Vec<serde_json::Value> {
    let queued: Vec<String> = redis::cmd("LRANGE")
        .arg(queue)
        .arg(0)
        .arg(-1)
        .query_async(redis)
        .await
        .unwrap();
    let mut taken = Vec::new();
    for raw in queued {
        let job: serde_json::Value = serde_json::from_str(&raw).unwrap_or_default();
        if wanted(&job) {
            let _: i64 = redis::cmd("LREM")
                .arg(queue)
                .arg(0)
                .arg(&raw)
                .query_async(redis)
                .await
                .unwrap();
            taken.push(job["args"].clone());
        }
    }
    taken
}

/// Mastodon's `after_create_commit` and `after_update_commit` callbacks: a local post, its edit and
/// a profile change each trigger their webhook. None ever did.
#[tokio::test]
async fn local_posts_and_profile_changes_trigger_their_webhooks() {
    let Some((pool, mut redis)) =
        crate::support::db::pg_and_redis("redis://127.0.0.1:6379/5").await
    else {
        return;
    };
    cleanup(&pool).await;
    seed(&pool).await;
    let state = state(pool.clone(), redis.clone());

    let (status, body) = send(
        &state,
        Method::POST,
        "/api/v1/statuses",
        serde_json::json!({"status": "hooked"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let id: i64 = serde_json::from_str::<serde_json::Value>(&body).unwrap()["id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    let (status, body) = send(
        &state,
        Method::PUT,
        &format!("/api/v1/statuses/{id}"),
        serde_json::json!({"status": "hooked again"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = send(
        &state,
        Method::PATCH,
        "/api/v1/accounts/update_credentials",
        serde_json::json!({"note": "hooked bio"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let triggered = take_jobs(&mut redis, "queue:default", |job| {
        job["class"] == "TriggerWebhookWorker"
            && (job["args"][2] == serde_json::json!(id)
                || job["args"][2] == serde_json::json!(ACCOUNT))
    })
    .await;
    cleanup(&pool).await;

    for expected in [
        serde_json::json!(["status.created", "Status", id]),
        serde_json::json!(["status.updated", "Status", id]),
        serde_json::json!(["account.updated", "Account", ACCOUNT]),
    ] {
        assert_eq!(
            triggered.iter().filter(|args| **args == expected).count(),
            1,
            "{expected} in {triggered:?}"
        );
    }
}

/// `TriggerWebhookWorker` finds the status through `default_scope { kept }`: a discarded one,
/// such as an old post the cleanup policy removed, is not sent.
#[tokio::test]
async fn a_discarded_status_is_not_sent() {
    let Some((pool, mut redis)) =
        crate::support::db::pg_and_redis("redis://127.0.0.1:6379/5").await
    else {
        return;
    };
    cleanup(&pool).await;
    seed(&pool).await;
    let webhook = mastodon::models::webhook::Webhook::create(
        &pool,
        HOOK_URL,
        &["status.updated"],
        None,
        None,
        None,
    )
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO statuses (id,account_id,text,local,visibility,deleted_at,created_at,updated_at) \
         VALUES ($1,$3,'kept',TRUE,0,NULL,now(),now()), ($2,$3,'discarded',TRUE,0,now(),now(),now())",
    )
    .bind(KEPT)
    .bind(DISCARDED)
    .bind(ACCOUNT)
    .execute(&pool)
    .await
    .unwrap();
    let renderer =
        mastodon::app::lib::inline_renderer::Renderer::resolve(&env(), RailsEnv::Production);
    for id in [KEPT, DISCARDED] {
        mastodon::app::workers::trigger_webhook_worker::perform(
            &pool,
            &mut redis,
            &renderer,
            "status.updated",
            "Status",
            id,
            chrono::Utc::now(),
        )
        .await
        .unwrap();
    }

    let deliveries = take_jobs(&mut redis, "queue:push", |job| {
        job["class"] == "Webhooks::DeliveryWorker"
            && job["args"][0] == serde_json::json!(webhook.id)
    })
    .await;
    cleanup(&pool).await;

    assert_eq!(deliveries.len(), 1, "{deliveries:?}");
    assert!(deliveries[0][1]
        .as_str()
        .unwrap()
        .contains(&format!("\"id\":\"{KEPT}\"")));
}
