use chrono::Utc;
use mastodon::app::lib::request::{Environment, Transport};
use mastodon::config::env::{Env, RailsEnv};
use mastodon::config::paperclip;
use mastodon::models::concerns::attachmentable::Storage;
use mastodon::models::concerns::remotable::Fetch;
use mastodon::models::user_auth::{
    find_for_omniauth, AvatarImport, ExternalEmailPolicy, OmniauthAuth, OmniauthConfig,
    OmniauthInfo,
};
use mastodon::support::paperclip::attachment::Options;
use mastodon::support::paperclip::storage::Backend;
use mastodon::vendor::cidr::Cidr;
use sqlx::PgPool;

const PROVIDER: &str = "user-auth-persistence";
const CASE_ACCOUNT: i64 = 9_698_200_001;
const LONG_ACCOUNT: i64 = 9_698_200_002;

async fn connect() -> Option<(PgPool, redis::aio::ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379/5").await
}

async fn cleanup(pool: &PgPool) {
    let account_ids: Vec<i64> = sqlx::query_scalar(
        "SELECT u.account_id FROM users u JOIN identities i ON i.user_id=u.id \
         WHERE i.provider=$1",
    )
    .bind(PROVIDER)
    .fetch_all(pool)
    .await
    .unwrap_or_default();
    let _ = sqlx::query("DELETE FROM identities WHERE provider=$1")
        .bind(PROVIDER)
        .execute(pool)
        .await;
    if !account_ids.is_empty() {
        let _ = sqlx::query("DELETE FROM users WHERE account_id=ANY($1)")
            .bind(&account_ids)
            .execute(pool)
            .await;
        let _ = sqlx::query("DELETE FROM accounts WHERE id=ANY($1)")
            .bind(&account_ids)
            .execute(pool)
            .await;
    }
    let _ = sqlx::query("DELETE FROM accounts WHERE id=ANY($1)")
        .bind(vec![CASE_ACCOUNT, LONG_ACCOUNT])
        .execute(pool)
        .await;
}

fn auth(uid: &str, email: &str) -> OmniauthAuth {
    OmniauthAuth {
        provider: PROVIDER.to_owned(),
        uid: uid.to_owned(),
        eole_uid: None,
        info: OmniauthInfo {
            email: Some(email.to_owned()),
            verified: true,
            full_name: Some("Auth Persistence".to_owned()),
            ..OmniauthInfo::default()
        },
        assume_email_is_verified: false,
    }
}

#[tokio::test]
async fn omniauth_creation_attaches_identity_keys_and_collision_safe_username() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    cleanup(&pool).await;

    sqlx::query(
        "INSERT INTO accounts (id,username,created_at,updated_at) VALUES \
         ($1,'CaseCollision',now(),now()),\
         ($2,'zzzzzzzzzzzzzzzzzzzzzzzzzzzzzz',now(),now())",
    )
    .bind(CASE_ACCOUNT)
    .bind(LONG_ACCOUNT)
    .execute(&pool)
    .await
    .unwrap();

    let root = tempfile::tempdir().unwrap();
    let env: Env = [(
        "PAPERCLIP_ROOT_PATH".to_owned(),
        root.path().to_string_lossy().into_owned(),
    )]
    .into_iter()
    .collect();
    let options: Options = paperclip::resolve(&env, RailsEnv::Test, "/srv/mastodon");
    let store = Backend::Filesystem;
    let environment = Environment {
        user_agent: "Mastodon/test".to_owned(),
        transport: Transport::default(),
        exceptions: vec![Cidr::parse("127.0.0.0/8").unwrap()],
    };
    let config = OmniauthConfig {
        allow_unsafe_reattach: false,
        email_policy: ExternalEmailPolicy {
            skip_mx_check: true,
            ..ExternalEmailPolicy::default()
        },
    };

    for (uid, email, expected_username) in [
        (
            "casecollision",
            "omniauth-case@example.com",
            "casecollision_1",
        ),
        (
            "zzzzzzzzzzzzzzzzzzzzzzzzzzzzzz",
            "omniauth-long@example.com",
            "zzzzzzzzzzzzzzzzzzzzzzzzzzzz_1",
        ),
    ] {
        let user = find_for_omniauth(
            &pool,
            &mut redis,
            &config,
            &auth(uid, email),
            None,
            AvatarImport {
                storage: Storage {
                    options: &options,
                    store: &store,
                },
                fetch: Fetch {
                    date: "Wed, 21 Oct 2015 07:28:00 GMT",
                    environment: &environment,
                    signer: None,
                },
            },
            Utc::now(),
        )
        .await
        .unwrap();
        let username: String = sqlx::query_scalar("SELECT username FROM accounts WHERE id=$1")
            .bind(user.account_id)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(username, expected_username);
        let keypairs: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM keypairs \
             WHERE account_id=$1 AND private_key IS NOT NULL AND public_key <> ''",
        )
        .bind(user.account_id)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(keypairs, 1);
        assert_eq!(username.chars().count(), expected_username.chars().count());
        let attached: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM identities \
             WHERE provider=$1 AND uid=$2 AND user_id=$3)",
        )
        .bind(PROVIDER)
        .bind(uid)
        .bind(user.id)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert!(attached);
    }

    cleanup(&pool).await;
}
