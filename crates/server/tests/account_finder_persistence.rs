use mastodon::app::lib::webfinger_resource::{self, Config};
use mastodon::models::account;
use serde_json::Value;
use sqlx::PgPool;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/account_finder.json")).expect("valid JSON")
}

async fn clear(pool: &PgPool, prefix: &str) {
    sqlx::query("DELETE FROM accounts WHERE username LIKE $1")
        .bind(format!("{prefix}%"))
        .execute(pool)
        .await
        .expect("clear seeded accounts");
}

#[tokio::test]
async fn finders_match_rails() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    let fixture = fixture();
    let prefix = fixture["prefix"].as_str().unwrap();
    clear(&pool, prefix).await;

    let seeds = fixture["seeds"].as_array().unwrap();
    let mut ids = vec![0_i64; seeds.len()];
    for seed in seeds {
        let username = seed["username"].as_str().unwrap();
        let domain = seed["stored_domain"].as_str();
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO accounts (username, domain, uri, created_at, updated_at) \
             VALUES ($1, $2, NULLIF($3, ''), now(), now()) RETURNING id",
        )
        .bind(username)
        .bind(domain)
        .bind(domain.map(|domain| format!("https://{domain}/users/{username}")))
        .fetch_one(&pool)
        .await
        .expect("seed account");
        ids[seed["position"].as_u64().unwrap() as usize] = id;
    }

    for case in fixture["lookups"].as_array().unwrap() {
        let username = case["username"].as_str().unwrap();
        let domain = case["domain"].as_str();

        let local = account::find_local(&pool, username)
            .await
            .expect("find_local query");
        assert_eq!(
            local.map(|row| ids.iter().position(|&id| id == row.id).unwrap() as u64),
            case["find_local"].as_u64(),
            "find_local({username:?})"
        );

        let remote = account::find_remote(&pool, username, domain)
            .await
            .expect("find_remote query");
        assert_eq!(
            remote.map(|row| ids.iter().position(|&id| id == row.id).unwrap() as u64),
            case["find_remote"].as_u64(),
            "find_remote({username:?}, {domain:?})"
        );
    }

    let local_id = ids[0];
    let remote_id = ids[2];
    assert_eq!(
        account::find_local_by_id(&pool, local_id)
            .await
            .expect("local account")
            .id,
        local_id
    );
    assert!(account::find_local_by_id(&pool, remote_id).await.is_err());

    webfinger_resolution(&pool, prefix, ids[0]).await;

    clear(&pool, prefix).await;
}

async fn webfinger_resolution(pool: &PgPool, prefix: &str, local_id: i64) {
    let config = Config {
        local_domain: "local.example".to_owned(),
        web_domain: "web.example".to_owned(),
        alternate_domains: vec![],
    };
    let username = format!("{prefix}alice");

    for resource in [
        format!("acct:{username}@local.example"),
        format!("https://local.example/users/{username}"),
        format!("https://local.example/@{username}"),
        format!("https://local.example/ap/users/{local_id}"),
        format!("acct:{}@local.example", username.to_uppercase()),
    ] {
        let row = webfinger_resource::resolve(pool, &resource, &config)
            .await
            .unwrap_or_else(|e| panic!("{resource}: {e:?}"));
        assert_eq!(row.id, local_id, "{resource}");
    }

    for resource in [
        format!("acct:{username}@remote.example"),
        format!("https://local.example/users/{username}/statuses/1"),
        "not-a-resource".to_owned(),
    ] {
        assert!(
            webfinger_resource::resolve(pool, &resource, &config)
                .await
                .is_err(),
            "{resource} must not resolve"
        );
    }
}

#[tokio::test]
async fn representative_creates_repairs_and_is_idempotent() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    let expected = &fixture()["representative"];

    sqlx::query("DELETE FROM accounts WHERE id = $1")
        .bind(mastodon::models::account::INSTANCE_ACTOR_ID)
        .execute(&pool)
        .await
        .expect("clear instance actor");

    let created = account::representative(&pool).await.expect("creates");
    assert_eq!(
        created.username,
        expected["created_username"].as_str().unwrap()
    );
    assert_eq!(
        created.actor_type.as_deref(),
        expected["created_actor_type"].as_str()
    );
    assert_eq!(
        created.locked,
        expected["created_locked"].as_bool().unwrap()
    );
    assert_eq!(
        has_local_keys(&pool).await,
        expected["created_has_keys"].as_bool().unwrap()
    );
    assert_eq!(
        keypair_count(&pool).await,
        expected["created_keypairs"].as_i64().unwrap()
    );
    let public_key: String =
        sqlx::query_scalar("SELECT public_key FROM keypairs WHERE account_id = $1")
            .bind(mastodon::models::account::INSTANCE_ACTOR_ID)
            .fetch_one(&pool)
            .await
            .expect("instance actor keypair");
    assert!(public_key.starts_with("-----BEGIN PUBLIC KEY-----"));

    sqlx::query("UPDATE accounts SET username = 'localhost:3000', public_key = '' WHERE id = $1")
        .bind(mastodon::models::account::INSTANCE_ACTOR_ID)
        .execute(&pool)
        .await
        .expect("regress the instance actor");
    sqlx::query("DELETE FROM keypairs WHERE account_id = $1")
        .bind(mastodon::models::account::INSTANCE_ACTOR_ID)
        .execute(&pool)
        .await
        .expect("drop the instance actor's keys");

    let repaired = account::representative(&pool).await.expect("repairs");
    assert_eq!(
        repaired.username,
        expected["repaired_username"].as_str().unwrap()
    );
    assert_eq!(
        has_local_keys(&pool).await,
        expected["repaired_has_keys"].as_bool().unwrap()
    );
    let repaired_key = instance_actor_public_key(&pool).await;
    assert_eq!(
        keypair_count(&pool).await,
        expected["repaired_keypairs"].as_i64().unwrap()
    );

    let again = account::representative(&pool).await.expect("idempotent");
    assert_eq!(
        again.username,
        expected["stable_username"].as_str().unwrap()
    );
    assert_eq!(
        instance_actor_public_key(&pool).await == repaired_key,
        expected["stable_same_key"].as_bool().unwrap()
    );
    assert_eq!(
        keypair_count(&pool).await,
        expected["stable_keypairs"].as_i64().unwrap()
    );
}

async fn keypair_count(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM keypairs WHERE account_id = $1")
        .bind(mastodon::models::account::INSTANCE_ACTOR_ID)
        .fetch_one(pool)
        .await
        .expect("count keypairs")
}

async fn has_local_keys(pool: &sqlx::PgPool) -> bool {
    sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM keypairs WHERE account_id = $1 \
         AND private_key IS NOT NULL AND private_key <> '' AND public_key <> '')",
    )
    .bind(mastodon::models::account::INSTANCE_ACTOR_ID)
    .fetch_one(pool)
    .await
    .expect("keypair lookup")
}

async fn instance_actor_public_key(pool: &sqlx::PgPool) -> Option<String> {
    sqlx::query_scalar("SELECT public_key FROM keypairs WHERE account_id = $1 ORDER BY id LIMIT 1")
        .bind(mastodon::models::account::INSTANCE_ACTOR_ID)
        .fetch_optional(pool)
        .await
        .expect("keypair lookup")
}
