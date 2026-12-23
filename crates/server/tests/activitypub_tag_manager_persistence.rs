use std::time::Duration;

use mastodon::app::lib::activitypub_tag_manager::{LoadedStatusAudience, Recipient};
use sqlx::postgres::PgPoolOptions;

const AUTHOR_ID: i64 = 9_644_001;
const FOLLOWER_ID: i64 = 9_644_002;
const REQUESTER_ID: i64 = 9_644_003;
const STATUS_ID: i64 = 9_644_004;

#[tokio::test]
async fn audience_loader_resolves_mentions_follows_and_requests() {
    let url = std::env::var("TEST_DATABASE_URL")
        .unwrap_or_else(|_| "postgresql://localhost/mastodon_test".to_owned());
    let Ok(pool) = PgPoolOptions::new()
        .acquire_timeout(Duration::from_secs(2))
        .connect(&url)
        .await
    else {
        eprintln!("skipping: PostgreSQL unavailable");
        return;
    };
    let ids = [AUTHOR_ID, FOLLOWER_ID, REQUESTER_ID];

    let _ = sqlx::query("DELETE FROM mentions WHERE status_id = $1")
        .bind(STATUS_ID)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM statuses WHERE id = $1")
        .bind(STATUS_ID)
        .execute(&pool)
        .await;
    for table in ["follows", "follow_requests"] {
        let sql = format!("DELETE FROM {table} WHERE account_id = ANY($1)");
        let _ = sqlx::query(sqlx::AssertSqlSafe(&*sql))
            .bind(&ids[..])
            .execute(&pool)
            .await;
    }
    let _ = sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind(&ids[..])
        .execute(&pool)
        .await;

    // The requester has no actor type, as Mastodon leaves it on local accounts.
    sqlx::query(
        "INSERT INTO accounts (id,username,domain,actor_type,silenced_at,created_at,updated_at) VALUES \
         ($1,'audience-author',NULL,'Person',now(),now(),now()), \
         ($2,'audience-follower','follower.example','Group',NULL,now(),now()), \
         ($3,'audience-requester','requester.example',NULL,NULL,now(),now())",
    )
    .bind(AUTHOR_ID)
    .bind(FOLLOWER_ID)
    .bind(REQUESTER_ID)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO statuses (id,account_id,text,visibility,created_at,updated_at) \
         VALUES ($1,$2,'',3,now(),now())",
    )
    .bind(STATUS_ID)
    .bind(AUTHOR_ID)
    .execute(&pool)
    .await
    .unwrap();
    for account_id in [FOLLOWER_ID, REQUESTER_ID] {
        sqlx::query(
            "INSERT INTO mentions (account_id,status_id,created_at,updated_at) \
             VALUES ($1,$2,now(),now())",
        )
        .bind(account_id)
        .bind(STATUS_ID)
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO follows (account_id,target_account_id,created_at,updated_at) \
         VALUES ($1,$2,now(),now())",
    )
    .bind(FOLLOWER_ID)
    .bind(AUTHOR_ID)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO follow_requests (account_id,target_account_id,created_at,updated_at) \
         VALUES ($1,$2,now(),now())",
    )
    .bind(REQUESTER_ID)
    .bind(AUTHOR_ID)
    .execute(&pool)
    .await
    .unwrap();

    let audience = LoadedStatusAudience::load(&pool, STATUS_ID).await.unwrap();
    assert_eq!(
        audience
            .to()
            .iter()
            .map(|entry| entry.recipient)
            .collect::<Vec<_>>(),
        [
            Recipient::Actor(FOLLOWER_ID),
            Recipient::Followers(FOLLOWER_ID),
            Recipient::Actor(REQUESTER_ID),
        ]
    );
    assert!(audience.cc().is_empty());

    sqlx::query("DELETE FROM mentions WHERE status_id = $1")
        .bind(STATUS_ID)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM statuses WHERE id = $1")
        .bind(STATUS_ID)
        .execute(&pool)
        .await
        .unwrap();
    for table in ["follows", "follow_requests"] {
        let sql = format!("DELETE FROM {table} WHERE account_id = ANY($1)");
        sqlx::query(sqlx::AssertSqlSafe(&*sql))
            .bind(&ids[..])
            .execute(&pool)
            .await
            .unwrap();
    }
    sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind(&ids[..])
        .execute(&pool)
        .await
        .unwrap();
}
