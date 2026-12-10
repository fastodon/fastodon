use std::ops::RangeInclusive;
use std::panic::AssertUnwindSafe;
use std::time::Duration;

use chrono::NaiveDateTime;
use futures_util::{FutureExt, StreamExt};
use mastodon::app::lib::access_token_extension::{
    destroy, expired_ids_at, not_revoked_ids, revoke, revoked_ids, update_last_used,
};
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;

const ACCOUNT: i64 = 9_688_000_001;
const USER: i64 = 9_688_000_002;
const APPLICATION: i64 = 9_688_000_003;
const TOKEN_BASE: i64 = 9_688_000_100;
const TOKENS: RangeInclusive<i64> = TOKEN_BASE + 1..=TOKEN_BASE + 6;

/// The scopes read the whole shared table, where other tests and suites leave their own
/// tokens, so keep only the IDs this test inserted, sorted.
fn own(mut ids: Vec<i64>) -> Vec<i64> {
    ids.retain(|id| TOKENS.contains(id));
    ids.sort_unstable();
    ids
}

async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM oauth_access_tokens WHERE resource_owner_id=$1")
        .bind(USER)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM oauth_applications WHERE id=$1")
        .bind(APPLICATION)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id=$1")
        .bind(USER)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id=$1")
        .bind(ACCOUNT)
        .execute(pool)
        .await;
}

#[tokio::test]
async fn scopes_updates_and_callbacks_match_access_token_extension() {
    let database_url = std::env::var("TEST_DATABASE_URL")
        .unwrap_or_else(|_| "postgresql://localhost/mastodon_test".to_owned());
    let Ok(pool) = PgPoolOptions::new()
        .acquire_timeout(Duration::from_secs(2))
        .connect(&database_url)
        .await
    else {
        return;
    };
    let redis_url =
        std::env::var("TEST_REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379".to_owned());
    let Ok(client) = redis::Client::open(redis_url) else {
        return;
    };
    let Ok(redis) = redis::aio::ConnectionManager::new(client.clone()).await else {
        return;
    };
    cleanup(&pool).await;
    // Clean up even when an assertion panics, so no fixture row outlives the test.
    let outcome = AssertUnwindSafe(exercise_access_token_extension(pool.clone(), client, redis))
        .catch_unwind()
        .await;
    cleanup(&pool).await;
    if let Err(panic) = outcome {
        std::panic::resume_unwind(panic);
    }
}

async fn exercise_access_token_extension(
    pool: PgPool,
    client: redis::Client,
    mut redis: redis::aio::ConnectionManager,
) {
    let now = NaiveDateTime::parse_from_str("2026-07-29 12:00:00", "%F %T").unwrap();

    sqlx::query(
        "INSERT INTO accounts (id,username,created_at,updated_at) \
         VALUES ($1,'access-token-extension',now(),now())",
    )
    .bind(ACCOUNT)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO users (id,account_id,email,created_at,updated_at) \
         VALUES ($1,$2,'access-token-extension@example.com',now(),now())",
    )
    .bind(USER)
    .bind(ACCOUNT)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO oauth_applications \
         (id,name,uid,secret,redirect_uri,scopes) \
         VALUES ($1,'access tokens','access-tokens-uid','secret',\
                 'https://callback.example','read')",
    )
    .bind(APPLICATION)
    .execute(&pool)
    .await
    .unwrap();

    for (offset, created_at, expires_in, revoked_at) in [
        (1, "2026-07-29 11:59:49", Some(10), None),
        (2, "2026-07-29 11:59:50", Some(10), None),
        (3, "2026-07-29 11:59:51", Some(10), None),
        (4, "2026-07-29 11:00:00", None, Some("2026-07-29 11:59:59")),
        (5, "2026-07-29 11:00:00", None, Some("2026-07-29 12:00:00")),
        (6, "2026-07-29 11:00:00", None, Some("2026-07-29 12:00:01")),
    ] {
        sqlx::query(
            "INSERT INTO oauth_access_tokens \
             (id,application_id,resource_owner_id,token,scopes,expires_in,created_at,revoked_at) \
             VALUES ($1,$2,$3,$4,'read',$5,$6,$7)",
        )
        .bind(TOKEN_BASE + offset)
        .bind(APPLICATION)
        .bind(USER)
        .bind(format!("access-token-{offset}"))
        .bind(expires_in)
        .bind(NaiveDateTime::parse_from_str(created_at, "%F %T").unwrap())
        .bind(revoked_at.map(|value| NaiveDateTime::parse_from_str(value, "%F %T").unwrap()))
        .execute(&pool)
        .await
        .unwrap();
    }

    let expired = own(expired_ids_at(&pool, now).await.unwrap());
    assert_eq!(expired, [TOKEN_BASE + 1]);
    let revoked_scope = own(revoked_ids(&pool, now).await.unwrap());
    assert_eq!(revoked_scope, [TOKEN_BASE + 4]);
    let not_revoked = own(not_revoked_ids(&pool).await.unwrap());
    assert_eq!(
        not_revoked,
        [TOKEN_BASE + 1, TOKEN_BASE + 2, TOKEN_BASE + 3]
    );

    let mut pubsub = client.get_async_pubsub().await.unwrap();
    for id in [TOKEN_BASE + 1, TOKEN_BASE + 3, TOKEN_BASE + 6] {
        pubsub
            .subscribe(format!("timeline:access_token:{id}"))
            .await
            .unwrap();
    }
    let mut messages = pubsub.on_message();

    assert!(revoke(&pool, &mut redis, TOKEN_BASE + 1, now)
        .await
        .unwrap());
    let message = tokio::time::timeout(Duration::from_secs(2), messages.next())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        message.get_channel_name(),
        format!("timeline:access_token:{}", TOKEN_BASE + 1)
    );
    assert_eq!(
        message.get_payload::<String>().unwrap(),
        r#"{"event":"kill"}"#
    );

    assert!(
        update_last_used(&pool, &mut redis, TOKEN_BASE + 3, now, "192.0.2.4")
            .await
            .unwrap()
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(100), messages.next())
            .await
            .is_err()
    );
    let last_used: (NaiveDateTime, String) = sqlx::query_as(
        "SELECT last_used_at,last_used_ip::text FROM oauth_access_tokens WHERE id=$1",
    )
    .bind(TOKEN_BASE + 3)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(last_used, (now, "192.0.2.4/32".to_owned()));

    assert!(
        update_last_used(&pool, &mut redis, TOKEN_BASE + 6, now, "2001:db8::4")
            .await
            .unwrap()
    );
    let message = tokio::time::timeout(Duration::from_secs(2), messages.next())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        message.get_channel_name(),
        format!("timeline:access_token:{}", TOKEN_BASE + 6)
    );

    assert!(destroy(&pool, &mut redis, TOKEN_BASE + 3).await.unwrap());
    let message = tokio::time::timeout(Duration::from_secs(2), messages.next())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        message.get_channel_name(),
        format!("timeline:access_token:{}", TOKEN_BASE + 3)
    );
    assert!(!destroy(&pool, &mut redis, TOKEN_BASE + 3).await.unwrap());
}
