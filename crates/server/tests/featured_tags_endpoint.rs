use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use mastodon::config::{Env, RailsEnv};
use mastodon::{AppState, AppStateData};
use sqlx::PgPool;
use tower::ServiceExt;

const ACCOUNT: i64 = 9_698_500_001;
const USER: i64 = 9_698_500_002;
const APPLICATION: i64 = 9_698_500_003;
const TOKEN: i64 = 9_698_500_004;
const BEARER: &str = "featured-tags-endpoint-token";

fn state(pool: PgPool, redis: redis::aio::ConnectionManager) -> AppState {
    let env = Env::from([
        ("RAILS_ENV".to_owned(), "production".to_owned()),
        ("LOCAL_DOMAIN".to_owned(), "example.test".to_owned()),
        (
            "SECRET_KEY_BASE".to_owned(),
            "featured-tags-endpoint-secret".to_owned(),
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
    for sql in [
        "DELETE FROM featured_tags WHERE account_id=$1",
        "DELETE FROM keypairs WHERE account_id=$1",
        "DELETE FROM oauth_access_tokens WHERE id=$1",
        "DELETE FROM oauth_applications WHERE id=$1",
        "DELETE FROM users WHERE id=$1",
        "DELETE FROM accounts WHERE id=$1",
    ] {
        let id = if sql.contains("oauth_access_tokens") {
            TOKEN
        } else if sql.contains("oauth_applications") {
            APPLICATION
        } else if sql.contains("users") {
            USER
        } else {
            ACCOUNT
        };
        let _ = sqlx::query(sql).bind(id).execute(pool).await;
    }
    // Featuring creates the hashtag itself; leave no row behind for tests that seed fixed ids.
    let _ = sqlx::query("DELETE FROM tags WHERE name='featuredtagsendpoint'")
        .execute(pool)
        .await;
}

async fn seed(pool: &PgPool) {
    let (private_key, public_key) = mastodon::models::account::generate_keys().unwrap();
    sqlx::query(
        "INSERT INTO accounts (id,username,created_at,updated_at) \
         VALUES ($1,'featuredtagsendpoint',now(),now())",
    )
    .bind(ACCOUNT)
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
         current_sign_in_at,approved,created_at,updated_at) \
         VALUES ($1,$2,'featured-tags-endpoint@example.test','hash',now(),now(),TRUE,now(),now())",
    )
    .bind(USER)
    .bind(ACCOUNT)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO oauth_applications \
         (id,name,uid,secret,redirect_uri,scopes,superapp,confidential,created_at,updated_at) \
         VALUES ($1,'featured tags client','featured-tags-client','secret',\
                 'urn:ietf:wg:oauth:2.0:oob','read write',FALSE,TRUE,now(),now())",
    )
    .bind(APPLICATION)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO oauth_access_tokens \
         (id,application_id,resource_owner_id,token,scopes,created_at) \
         VALUES ($1,$2,$3,$4,'read:accounts write:accounts',now())",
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
    json: Option<&str>,
) -> (StatusCode, String) {
    let mut request = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::HOST, "example.test")
        .header("x-forwarded-proto", "https")
        .header(header::AUTHORIZATION, format!("Bearer {BEARER}"))
        .extension(axum::extract::ConnectInfo(std::net::SocketAddr::from((
            [127, 0, 0, 1],
            0,
        ))));
    let body = match json {
        Some(json) => {
            request = request.header(header::CONTENT_TYPE, "application/json");
            Body::from(json.to_owned())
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

/// Featuring and unfeaturing a hashtag signs the `Add`/`Remove` it distributes. The handlers once
/// gave the signer the HTTP `Date` header's format as the signature's `created`, which is no
/// `xsd:dateTime`, so every one of these requests failed with 500.
#[tokio::test]
async fn featuring_a_hashtag_signs_its_activity_and_succeeds() {
    let Some((pool, redis)) = crate::support::db::pg_and_redis("redis://127.0.0.1:6379/5").await
    else {
        return;
    };
    cleanup(&pool).await;
    seed(&pool).await;
    let state = state(pool.clone(), redis);

    let (status, body) = send(
        &state,
        Method::POST,
        "/api/v1/featured_tags",
        Some(r#"{"name":"featuredtagsendpoint"}"#),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let created: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(created["name"], "featuredtagsendpoint", "{body}");
    let id = created["id"].as_str().unwrap().to_owned();

    let (status, body) = send(
        &state,
        Method::DELETE,
        &format!("/api/v1/featured_tags/{id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let (status, body) = send(
        &state,
        Method::POST,
        "/api/v1/tags/featuredtagsendpoint/feature",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = send(
        &state,
        Method::POST,
        "/api/v1/tags/featuredtagsendpoint/unfeature",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    cleanup(&pool).await;
}

/// A hashtag nobody has used yet is shown as `Tag.new`, whose id is `nil.to_s`: an empty string,
/// not a made-up `"0"` the web app would take for a real record.
#[tokio::test]
async fn a_hashtag_never_used_has_an_empty_id() {
    let Some((pool, redis)) = crate::support::db::pg_and_redis("redis://127.0.0.1:6379/5").await
    else {
        return;
    };
    cleanup(&pool).await;
    seed(&pool).await;
    let state = state(pool.clone(), redis);

    let (status, body) = send(
        &state,
        Method::GET,
        "/api/v1/tags/featuredtagsneverused",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let tag: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(tag["id"], "", "{body}");
    assert_eq!(tag["following"], false, "{body}");

    cleanup(&pool).await;
}
