use mastodon::app::services::app_sign_up_service::{self, Application, Registration};
use mastodon::config::RailsEnv;
use mastodon::models::user::{SignUp, SignUpContext};
use sqlx::PgPool;

const INVITER_ACCOUNT: i64 = 9_699_200_001;
const INVITER_USER: i64 = 9_699_200_002;
const APPLICATION: i64 = 9_699_200_003;
const MISSING_APPLICATION: i64 = 9_699_200_004;
const INVITE: i64 = 9_699_200_005;
const CLIENT_TOKEN: i64 = 9_699_200_006;
const INVITE_CODE: &str = "signupatomic";
const ROLLBACK_USERNAME: &str = "signup_atomic_rollback";
const ROLLBACK_EMAIL: &str = "signup-atomic-rollback@example.com";
const SUCCESS_USERNAME: &str = "signup_atomic_success";
const SUCCESS_EMAIL: &str = "signup-atomic-success@example.com";

async fn connect() -> Option<(PgPool, redis::aio::ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379/5").await
}

async fn cleanup(pool: &PgPool) {
    let usernames = [ROLLBACK_USERNAME, SUCCESS_USERNAME];
    let _ = sqlx::query("DELETE FROM accounts WHERE username = ANY($1)")
        .bind(usernames)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM oauth_applications WHERE id = $1")
        .bind(APPLICATION)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM invites WHERE id = $1")
        .bind(INVITE)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(INVITER_USER)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = $1")
        .bind(INVITER_ACCOUNT)
        .execute(pool)
        .await;
}

fn state(pool: &PgPool, redis: &redis::aio::ConnectionManager) -> mastodon::AppState {
    let env: mastodon::config::Env = [
        ("RAILS_ENV".to_owned(), "test".to_owned()),
        ("LOCAL_DOMAIN".to_owned(), "example.test".to_owned()),
    ]
    .into_iter()
    .collect();
    let request = mastodon::app::lib::request::Environment::resolve(&env, RailsEnv::Test).unwrap();
    mastodon::AppState::new(mastodon::AppStateData {
        database: mastodon::app::helpers::database_helper::Database::new(pool.clone(), None),
        redis: redis.clone(),
        worker_redis: redis.clone(),
        env: env.clone(),
        request: request.clone(),
        runtime: std::sync::Arc::new(
            mastodon::app::services::activitypub_context::Runtime::resolve(
                &env,
                RailsEnv::Test,
                request,
            ),
        ),
        vite: mastodon::ViteRuntime {
            config: mastodon::vendor::vite_ruby::Config::resolve(
                &env,
                RailsEnv::Test,
                env!("CARGO_MANIFEST_DIR"),
            ),
            manifest: Default::default(),
        },
        web: mastodon::app::views::page::WebRuntime::resolve(std::path::Path::new(env!(
            "MASTODON_WORKSPACE_ROOT"
        ))),
    })
}

fn sign_up(username: &str, email: &str, created_by_application_id: Option<i64>) -> SignUp {
    SignUp {
        email: Some(email.to_owned()),
        password: Some("12345678".to_owned()),
        password_confirmation: Some("12345678".to_owned()),
        agreement: true,
        username: Some(username.to_owned()),
        reason: Some("Foo bar".to_owned()),
        invite_code: Some(INVITE_CODE.to_owned()),
        sign_up_ip: Some("198.0.2.1".parse().unwrap()),
        created_by_application_id,
        ..SignUp::default()
    }
}

#[tokio::test]
async fn sign_up_and_access_token_commit_atomically() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    cleanup(&pool).await;

    sqlx::query(
        "INSERT INTO accounts (id,username,created_at,updated_at) \
         VALUES ($1,'signup_atomic_inviter',now(),now())",
    )
    .bind(INVITER_ACCOUNT)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO users \
         (id,account_id,email,confirmed_at,approved,disabled,created_at,updated_at) \
         VALUES ($1,$2,'signup-atomic-inviter@example.com',now(),TRUE,FALSE,now(),now())",
    )
    .bind(INVITER_USER)
    .bind(INVITER_ACCOUNT)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO oauth_applications \
         (id,name,uid,secret,redirect_uri,scopes,confidential,superapp,created_at,updated_at) \
         VALUES ($1,'signup atomic','signup-atomic-uid','secret',\
                 'https://callback.example','read write',TRUE,FALSE,now(),now())",
    )
    .bind(APPLICATION)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO oauth_access_tokens \
         (id,application_id,token,scopes,created_at) \
         VALUES ($1,$2,'signup-atomic-client-token','read write',now())",
    )
    .bind(CLIENT_TOKEN)
    .bind(APPLICATION)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO invites (id,user_id,code,uses,created_at,updated_at) \
         VALUES ($1,$2,$3,0,now(),now())",
    )
    .bind(INVITE)
    .bind(INVITER_USER)
    .bind(INVITE_CODE)
    .execute(&pool)
    .await
    .unwrap();

    let mut headers = axum::http::HeaderMap::new();
    headers.insert(
        axum::http::header::AUTHORIZATION,
        "Bearer signup-atomic-client-token".parse().unwrap(),
    );
    let client = mastodon::auth::CurrentUser::authenticate(&headers, &state(&pool, &redis))
        .await
        .unwrap();
    assert_eq!(client.user_id, 0);
    assert_eq!(client.account_id, 0);
    assert_eq!(client.application_id, Some(APPLICATION));
    assert_eq!(client.scopes, ["read", "write"]);

    let context = SignUpContext {
        registrations_mode: "open",
        require_invite_text: false,
        email_allowlist: "",
        email_denylist: "",
        min_age: None,
        postpone_confirmation_emails: false,
        rails_env: RailsEnv::Test,
        pepper: None,
    };
    let registration = Registration {
        single_user_mode: false,
        omniauth_only: false,
        registrations_mode: "open".to_owned(),
        access_token_expires_in: None,
        use_refresh_token: false,
    };
    let remote_ip = "198.0.2.1".parse().unwrap();

    let rollback = app_sign_up_service::call(
        &pool,
        &mut redis,
        &Application {
            id: MISSING_APPLICATION,
            scopes: "read write".to_owned(),
        },
        remote_ip,
        &sign_up(ROLLBACK_USERNAME, ROLLBACK_EMAIL, None),
        &registration,
        &context,
    )
    .await;
    assert!(rollback.is_err());

    let rollback_account: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM accounts WHERE username = $1)")
            .bind(ROLLBACK_USERNAME)
            .fetch_one(&pool)
            .await
            .unwrap();
    let rollback_user: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM users WHERE email = $1)")
            .bind(ROLLBACK_EMAIL)
            .fetch_one(&pool)
            .await
            .unwrap();
    let rollback_request: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM user_invite_requests WHERE text = 'Foo bar')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let invite_uses: i32 = sqlx::query_scalar("SELECT uses FROM invites WHERE id = $1")
        .bind(INVITE)
        .fetch_one(&pool)
        .await
        .unwrap();
    let rollback_tokens: i64 =
        sqlx::query_scalar("SELECT count(*) FROM oauth_access_tokens WHERE application_id = $1")
            .bind(MISSING_APPLICATION)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(!rollback_account);
    assert!(!rollback_user);
    assert!(!rollback_request);
    assert_eq!(invite_uses, 0);
    assert_eq!(rollback_tokens, 0);

    let token_id = app_sign_up_service::call(
        &pool,
        &mut redis,
        &Application {
            id: APPLICATION,
            scopes: "read write".to_owned(),
        },
        remote_ip,
        &sign_up(SUCCESS_USERNAME, SUCCESS_EMAIL, Some(APPLICATION)),
        &registration,
        &context,
    )
    .await
    .unwrap();

    let (resource_owner_id, scopes): (Option<i64>, String) =
        sqlx::query_as("SELECT resource_owner_id,scopes FROM oauth_access_tokens WHERE id = $1")
            .bind(token_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    let user_id = resource_owner_id.unwrap();
    let (account_id, confirmed_at, confirmation_token, confirmation_sent_at, application_id): (
        i64,
        Option<chrono::NaiveDateTime>,
        Option<String>,
        Option<chrono::NaiveDateTime>,
        Option<i64>,
    ) = sqlx::query_as(
        "SELECT account_id,confirmed_at,confirmation_token,confirmation_sent_at,\
                created_by_application_id FROM users WHERE id = $1",
    )
    .bind(user_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    let username: String = sqlx::query_scalar("SELECT username FROM accounts WHERE id = $1")
        .bind(account_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    let request_text: Option<String> =
        sqlx::query_scalar("SELECT text FROM user_invite_requests WHERE user_id = $1")
            .bind(user_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    let invite_uses: i32 = sqlx::query_scalar("SELECT uses FROM invites WHERE id = $1")
        .bind(INVITE)
        .fetch_one(&pool)
        .await
        .unwrap();

    assert_eq!(scopes, "read write");
    assert!(confirmed_at.is_none());
    assert_eq!(confirmation_token.unwrap().len(), 20);
    assert!(confirmation_sent_at.is_some());
    assert_eq!(application_id, Some(APPLICATION));
    assert_eq!(username, SUCCESS_USERNAME);
    assert_eq!(request_text.as_deref(), Some("Foo bar"));
    assert_eq!(invite_uses, 1);

    cleanup(&pool).await;
}
