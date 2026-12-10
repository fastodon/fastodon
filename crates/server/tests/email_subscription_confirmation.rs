use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use chrono::Utc;
use mastodon::app::views::email_subscriptions::confirmations::show::{self, Show};
use mastodon::app::views::unsubscriptions::{
    create as unsubscription_create, show as unsubscription_show, Scope,
};
use mastodon::config::{Env, RailsEnv};
use mastodon::vendor::signed_global_id;
use mastodon::{AppState, AppStateData};
use redis::aio::ConnectionManager;
use sqlx::PgPool;
use tower::ServiceExt;

const ACCOUNT_ID: i64 = 9_698_200_001;
const SUBSCRIPTION_ID: i64 = 9_698_200_002;
const USER_ID: i64 = 9_698_200_003;
const SECRET: &str = "email-subscription-confirmation-secret";

async fn connect() -> Option<(PgPool, ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379/5").await
}

async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM email_subscriptions WHERE id=$1")
        .bind(SUBSCRIPTION_ID)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id=$1")
        .bind(USER_ID)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id=$1")
        .bind(ACCOUNT_ID)
        .execute(pool)
        .await;
}

fn state(pool: PgPool, redis: ConnectionManager) -> AppState {
    let env = Env::from([
        ("RAILS_ENV".to_owned(), "test".to_owned()),
        ("LOCAL_DOMAIN".to_owned(), "example.test".to_owned()),
        ("WEB_DOMAIN".to_owned(), "web.example.test".to_owned()),
        ("SECRET_KEY_BASE".to_owned(), SECRET.to_owned()),
        (
            "SMTP_FROM_ADDRESS".to_owned(),
            "sender@example.test".to_owned(),
        ),
    ]);
    let vite_config = mastodon::vendor::vite_ruby::Config::resolve(
        &Env::new(),
        RailsEnv::Test,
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
        request: mastodon::app::lib::request::Environment::resolve(&env, RailsEnv::Test).unwrap(),
        runtime: std::sync::Arc::new(
            mastodon::app::services::activitypub_context::Runtime::resolve(
                &env,
                RailsEnv::Test,
                mastodon::app::lib::request::Environment::resolve(&env, RailsEnv::Test).unwrap(),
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

async fn request(router: axum::Router, uri: &str) -> axum::response::Response {
    router
        .oneshot(
            Request::builder()
                .uri(uri)
                .extension(axum::extract::ConnectInfo(std::net::SocketAddr::from((
                    [127, 0, 0, 1],
                    0,
                ))))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap()
}

async fn post(
    router: axum::Router,
    uri: &str,
    body: String,
    cookie: Option<&str>,
) -> axum::response::Response {
    let mut request = Request::builder()
        .method(Method::POST)
        .uri(uri)
        .extension(axum::extract::ConnectInfo(std::net::SocketAddr::from((
            [127, 0, 0, 1],
            0,
        ))))
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, cookie);
    }
    router
        .oneshot(request.body(Body::from(body)).unwrap())
        .await
        .unwrap()
}

fn path(url: &str) -> &str {
    url.strip_prefix("http://web.example.test").unwrap()
}

fn rails_session_cookie(response: &axum::response::Response) -> Option<String> {
    response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .find(|value| value.starts_with("_mastodon_session="))
        .and_then(|value| value.split(';').next())
        .map(str::to_owned)
}

#[tokio::test]
async fn email_subscription_confirmation_and_unsubscription_match_rails() {
    let Some((pool, redis)) = connect().await else {
        eprintln!("skipping: PostgreSQL or Redis unavailable");
        return;
    };
    cleanup(&pool).await;
    sqlx::query(
        "INSERT INTO accounts (id,username,display_name,created_at,updated_at) \
         VALUES ($1,'alice','Alice <Admin>',now(),now())",
    )
    .bind(ACCOUNT_ID)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO users (id,account_id,email,settings,created_at,updated_at) \
         VALUES ($1,$2,'alice@example.test','{\"notification_emails.follow\":true}',now(),now())",
    )
    .bind(USER_ID)
    .bind(ACCOUNT_ID)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO email_subscriptions \
         (id,account_id,confirmation_token,confirmed_at,email,locale,created_at,updated_at) \
         VALUES ($1,$2,'confirmation-token',NULL,'reader@example.test','en',now(),now())",
    )
    .bind(SUBSCRIPTION_ID)
    .bind(ACCOUNT_ID)
    .execute(&pool)
    .await
    .unwrap();

    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "fixtures/email_subscription_confirmation.json"
    ))
    .unwrap();
    assert_eq!(
        show::render(&Show {
            locale: "en",
            display_name: "Alice <Admin>",
            sender: "sender@example.test",
            unsubscribe_url: "https://example.test/unsubscribe?token=signed-unsubscribe",
        }),
        fixture["show"].as_str().unwrap()
    );

    let router = mastodon::router(state(pool.clone(), redis));
    assert_eq!(
        request(router.clone(), "/email_subscriptions/confirmation")
            .await
            .status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request(
            router.clone(),
            "/email_subscriptions/confirmation?confirmation_token=unknown"
        )
        .await
        .status(),
        StatusCode::NOT_FOUND
    );

    let response = request(
        router.clone(),
        "/email_subscriptions/confirmation?confirmation_token=confirmation-token",
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(response.headers().contains_key("content-security-policy"));
    assert_eq!(response.headers()["cache-control"], "private, no-store");
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    let body = String::from_utf8(body.to_vec()).unwrap();
    assert!(body.contains("<h1 class=\"title\">\nYou&#39;re signed up\n</h1>"));
    assert!(body.contains("<strong>Alice &lt;Admin&gt;</strong>"));
    assert!(body.contains("<strong>sender@example.test</strong>"));

    let prefix = "href=\"http://web.example.test/unsubscribe?token=";
    let signed = body
        .split_once(prefix)
        .and_then(|(_, tail)| tail.split_once('\"'))
        .map(|(token, _)| token.replace("%3D", "="))
        .unwrap();
    let global_id = signed_global_id::locate(SECRET, &signed, "unsubscribe", Utc::now())
        .unwrap()
        .unwrap();
    assert_eq!(global_id.model, "EmailSubscription");
    assert_eq!(global_id.id, SUBSCRIPTION_ID);

    let confirmed_at: chrono::NaiveDateTime =
        sqlx::query_scalar("SELECT confirmed_at FROM email_subscriptions WHERE id=$1")
            .bind(SUBSCRIPTION_ID)
            .fetch_one(&pool)
            .await
            .unwrap();
    let response = request(
        router.clone(),
        "/email_subscriptions/confirmation?confirmation_token=confirmation-token",
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let repeated_confirmed_at: chrono::NaiveDateTime =
        sqlx::query_scalar("SELECT confirmed_at FROM email_subscriptions WHERE id=$1")
            .bind(SUBSCRIPTION_ID)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(repeated_confirmed_at, confirmed_at);

    let unsubscription_fixture: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/unsubscriptions.json")).unwrap();
    assert_eq!(
        unsubscription_show::render(&unsubscription_show::Show {
            locale: "en",
            scope: Scope::User {
                notification: "follow notification emails".to_owned(),
            },
            domain: "example.test",
            unsubscribe_path: "/unsubscribe",
            signed_token: Some("signed<&"),
            notification_type: Some("follow"),
            authenticity_token: None,
        }),
        unsubscription_fixture["show_user"].as_str().unwrap()
    );
    assert_eq!(
        unsubscription_show::render(&unsubscription_show::Show {
            locale: "en",
            scope: Scope::EmailSubscription {
                display_name: "Alice <Admin>".to_owned(),
            },
            domain: "example.test",
            unsubscribe_path: "/unsubscribe",
            signed_token: Some("signed<&"),
            notification_type: Some("follow"),
            authenticity_token: None,
        }),
        unsubscription_fixture["show_email_subscription"]
            .as_str()
            .unwrap()
    );
    assert_eq!(
        unsubscription_create::render(&unsubscription_create::Create {
            locale: "en",
            scope: Scope::User {
                notification: "follow notification emails".to_owned(),
            },
            domain: "example.test",
            root_path: "/",
        }),
        unsubscription_fixture["create_user"].as_str().unwrap()
    );
    assert_eq!(
        unsubscription_create::render(&unsubscription_create::Create {
            locale: "en",
            scope: Scope::EmailSubscription {
                display_name: "Alice <Admin>".to_owned(),
            },
            domain: "example.test",
            root_path: "/",
        }),
        unsubscription_fixture["create_email_subscription"]
            .as_str()
            .unwrap()
    );

    let routes = mastodon::config::Routes::new("web.example.test", false);
    let user_signed =
        signed_global_id::generate(SECRET, "User", USER_ID, "unsubscribe", Utc::now());
    let invalid_type_url = routes.unsubscribe_url(&user_signed, Some("invalid"));
    assert_eq!(
        request(router.clone(), path(&invalid_type_url))
            .await
            .status(),
        StatusCode::NOT_FOUND
    );

    let user_url = routes.unsubscribe_url(&user_signed, Some("follow"));
    let response = request(router.clone(), path(&user_url)).await;
    assert_eq!(response.status(), StatusCode::OK);
    let cookie = rails_session_cookie(&response).unwrap();
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    let body = String::from_utf8(body.to_vec()).unwrap();
    assert!(body.contains("Unsubscribe from follow notification emails?"));
    assert!(body.contains(
        "You'll stop receiving <strong>follow notification emails</strong> from Mastodon on <strong>example.test</strong>."
    ));
    assert!(!body.contains("%{type}"));
    assert!(!body.contains("%{domain}"));
    let authenticity_token = body
        .split_once("name=\"authenticity_token\" value=\"")
        .and_then(|(_, tail)| tail.split_once('\"'))
        .map(|(token, _)| token)
        .unwrap();
    let escape = mastodon::support::action_dispatch::session::escape;
    let form = format!(
        "token={}&type=follow&authenticity_token={}",
        escape(&user_signed),
        escape(authenticity_token)
    );
    let response = post(router.clone(), "/unsubscribe", form, Some(&cookie)).await;
    assert_eq!(response.status(), StatusCode::OK);
    let settings: String = sqlx::query_scalar("SELECT settings FROM users WHERE id=$1")
        .bind(USER_ID)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&settings).unwrap()["notification_emails.follow"],
        false
    );

    sqlx::query("UPDATE users SET settings='{\"notification_emails.follow\":true}' WHERE id=$1")
        .bind(USER_ID)
        .execute(&pool)
        .await
        .unwrap();
    let response = post(router.clone(), path(&user_url), String::new(), None).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(rails_session_cookie(&response).is_none());
    let settings: String = sqlx::query_scalar("SELECT settings FROM users WHERE id=$1")
        .bind(USER_ID)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&settings).unwrap()["notification_emails.follow"],
        false
    );

    let email_url = routes.unsubscribe_url(&signed, Some("invalid"));
    let response = request(router.clone(), path(&email_url)).await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    assert!(String::from_utf8(body.to_vec())
        .unwrap()
        .contains("Unsubscribe from Alice &lt;Admin&gt;?"));
    let response = post(router.clone(), path(&email_url), String::new(), None).await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    assert!(String::from_utf8(body.to_vec())
        .unwrap()
        .contains("You'll no longer receive emails from Alice &lt;Admin&gt;."));
    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM email_subscriptions WHERE id=$1)")
            .bind(SUBSCRIPTION_ID)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(!exists);
    assert_eq!(
        request(router, path(&email_url)).await.status(),
        StatusCode::NOT_FOUND
    );
    cleanup(&pool).await;
}
