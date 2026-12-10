use std::time::Duration;

use chrono::NaiveDateTime;
use mastodon::app::lib::access_grant_extension::{expired_ids_at, revoked_ids};
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;

const ACCOUNT: i64 = 9_687_000_001;
const USER: i64 = 9_687_000_002;
const APPLICATION: i64 = 9_687_000_003;
const GRANT_BASE: i64 = 9_687_000_100;

async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM oauth_access_grants WHERE resource_owner_id=$1")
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
async fn expired_and_revoked_scopes_match_strict_rails_boundaries() {
    let url = std::env::var("TEST_DATABASE_URL")
        .unwrap_or_else(|_| "postgresql://localhost/mastodon_test".to_owned());
    let Ok(pool) = PgPoolOptions::new()
        .acquire_timeout(Duration::from_secs(2))
        .connect(&url)
        .await
    else {
        return;
    };
    cleanup(&pool).await;
    let now = NaiveDateTime::parse_from_str("2026-07-29 12:00:00", "%F %T").unwrap();

    sqlx::query(
        "INSERT INTO accounts (id,username,created_at,updated_at) \
         VALUES ($1,'access-grant-extension',now(),now())",
    )
    .bind(ACCOUNT)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO users (id,account_id,email,created_at,updated_at) \
         VALUES ($1,$2,'access-grant-extension@example.com',now(),now())",
    )
    .bind(USER)
    .bind(ACCOUNT)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO oauth_applications \
         (id,name,uid,secret,redirect_uri,scopes) \
         VALUES ($1,'access grants','access-grants-uid','secret',\
                 'https://callback.example','read')",
    )
    .bind(APPLICATION)
    .execute(&pool)
    .await
    .unwrap();

    for (offset, created_at, expires_in, revoked_at) in [
        (1, "2026-07-29 11:59:49", 10, None),
        (2, "2026-07-29 11:59:50", 10, None),
        (3, "2026-07-29 11:59:51", 10, None),
        (4, "2026-07-29 11:00:00", 3600, Some("2026-07-29 11:59:59")),
        (5, "2026-07-29 11:00:00", 3600, Some("2026-07-29 12:00:00")),
        (6, "2026-07-29 11:00:00", 3600, Some("2026-07-29 12:00:01")),
    ] {
        sqlx::query(
            "INSERT INTO oauth_access_grants \
             (id,application_id,resource_owner_id,token,expires_in,redirect_uri,scopes,\
              created_at,revoked_at) \
             VALUES ($1,$2,$3,$4,$5,'https://callback.example','read',$6,$7)",
        )
        .bind(GRANT_BASE + offset)
        .bind(APPLICATION)
        .bind(USER)
        .bind(format!("access-grant-{offset}"))
        .bind(expires_in)
        .bind(NaiveDateTime::parse_from_str(created_at, "%F %T").unwrap())
        .bind(revoked_at.map(|value| NaiveDateTime::parse_from_str(value, "%F %T").unwrap()))
        .execute(&pool)
        .await
        .unwrap();
    }

    let mut expired = expired_ids_at(&pool, now).await.unwrap();
    expired.sort_unstable();
    assert_eq!(expired, [GRANT_BASE + 1]);
    let mut revoked = revoked_ids(&pool, now).await.unwrap();
    revoked.sort_unstable();
    assert_eq!(revoked, [GRANT_BASE + 4]);

    cleanup(&pool).await;
}
