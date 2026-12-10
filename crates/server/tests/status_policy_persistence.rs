use std::time::Duration;

use mastodon::policies::status_policy::{LoadedStatusFilterFacts, StatusPolicyFacts};
use sqlx::postgres::PgPoolOptions;

const AUTHOR_ID: i64 = 9_642_001;
const VIEWER_ID: i64 = 9_642_002;
const STATUS_ID: i64 = 9_642_003;

#[tokio::test]
async fn status_policy_loads_the_live_relationship_graph() {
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

    let _ = sqlx::query("DELETE FROM statuses WHERE id = $1")
        .bind(STATUS_ID)
        .execute(&pool)
        .await;
    for table in ["mentions", "follows", "blocks", "mutes"] {
        let sql = format!(
            "DELETE FROM {table} WHERE account_id IN ($1,$2) OR target_account_id IN ($1,$2)"
        );
        let _ = sqlx::query(sqlx::AssertSqlSafe(&*sql))
            .bind(AUTHOR_ID)
            .bind(VIEWER_ID)
            .execute(&pool)
            .await;
    }
    let _ = sqlx::query("DELETE FROM account_domain_blocks WHERE account_id IN ($1,$2)")
        .bind(AUTHOR_ID)
        .bind(VIEWER_ID)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id IN ($1,$2)")
        .bind(AUTHOR_ID)
        .bind(VIEWER_ID)
        .execute(&pool)
        .await;

    sqlx::query(
        "INSERT INTO accounts (id,username,domain,silenced_at,created_at,updated_at) VALUES \
         ($1,'policy-author','author.example',now(),now(),now()), \
         ($2,'policy-viewer','viewer.example',NULL,now(),now())",
    )
    .bind(AUTHOR_ID)
    .bind(VIEWER_ID)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO statuses (id,account_id,text,visibility,created_at,updated_at) \
         VALUES ($1,$2,'',2,now(),now())",
    )
    .bind(STATUS_ID)
    .bind(AUTHOR_ID)
    .execute(&pool)
    .await
    .unwrap();

    let initial = StatusPolicyFacts::load(&pool, STATUS_ID, Some(VIEWER_ID))
        .await
        .unwrap();
    assert!(!initial.show());

    sqlx::query(
        "INSERT INTO follows (account_id,target_account_id,created_at,updated_at) \
         VALUES ($1,$2,now(),now())",
    )
    .bind(VIEWER_ID)
    .bind(AUTHOR_ID)
    .execute(&pool)
    .await
    .unwrap();
    let followed = StatusPolicyFacts::load(&pool, STATUS_ID, Some(VIEWER_ID))
        .await
        .unwrap();
    assert!(followed.show());

    let filter = LoadedStatusFilterFacts::load(&pool, STATUS_ID, Some(VIEWER_ID))
        .await
        .unwrap();
    assert!(!filter.filtered(), "following exempts a silenced author");

    sqlx::query(
        "INSERT INTO mutes (account_id,target_account_id,created_at,updated_at) \
         VALUES ($1,$2,now(),now())",
    )
    .bind(VIEWER_ID)
    .bind(AUTHOR_ID)
    .execute(&pool)
    .await
    .unwrap();
    let muted = LoadedStatusFilterFacts::load(&pool, STATUS_ID, Some(VIEWER_ID))
        .await
        .unwrap();
    assert!(muted.filtered());
    assert_eq!(muted.filter_state_for_quote(), Some("muted_account"));

    sqlx::query("DELETE FROM statuses WHERE id = $1")
        .bind(STATUS_ID)
        .execute(&pool)
        .await
        .unwrap();
    for table in ["follows", "mutes"] {
        let sql = format!("DELETE FROM {table} WHERE account_id = $1");
        sqlx::query(sqlx::AssertSqlSafe(&*sql))
            .bind(VIEWER_ID)
            .execute(&pool)
            .await
            .unwrap();
    }
    sqlx::query("DELETE FROM accounts WHERE id IN ($1,$2)")
        .bind(AUTHOR_ID)
        .bind(VIEWER_ID)
        .execute(&pool)
        .await
        .unwrap();
}
