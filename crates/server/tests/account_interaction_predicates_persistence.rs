use std::time::Duration;

use mastodon::models::account;
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;

const AUTHOR: i64 = 9_684_000_001;
const VIEWER: i64 = 9_684_000_002;
const ORIGINAL: i64 = 9_684_000_101;
const REBLOG: i64 = 9_684_000_102;

const ACCOUNTS: [i64; 2] = [AUTHOR, VIEWER];
const STATUSES: [i64; 2] = [ORIGINAL, REBLOG];

async fn cleanup(pool: &PgPool) {
    for table in ["favourites", "bookmarks", "status_pins"] {
        let _ = sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE status_id=ANY($1)"
        )))
        .bind(&STATUSES[..])
        .execute(pool)
        .await;
    }
    let _ = sqlx::query("DELETE FROM statuses WHERE id=ANY($1)")
        .bind(&STATUSES[..])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id=ANY($1)")
        .bind(&ACCOUNTS[..])
        .execute(pool)
        .await;
}

#[tokio::test]
async fn only_reblogged_crosses_the_discard_boundary() {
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

    for (id, name) in [(AUTHOR, "author"), (VIEWER, "viewer")] {
        sqlx::query(
            "INSERT INTO accounts (id,username,created_at,updated_at) \
             VALUES ($1,$2,now(),now())",
        )
        .bind(id)
        .bind(format!("interaction-{name}"))
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO statuses (id,account_id,text,local,visibility,created_at,updated_at) \
         VALUES ($1,$2,'',TRUE,0,now(),now())",
    )
    .bind(ORIGINAL)
    .bind(AUTHOR)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO statuses \
         (id,account_id,text,local,visibility,reblog_of_id,created_at,updated_at) \
         VALUES ($1,$2,'',TRUE,0,$3,now(),now())",
    )
    .bind(REBLOG)
    .bind(VIEWER)
    .bind(ORIGINAL)
    .execute(&pool)
    .await
    .unwrap();
    for table in ["favourites", "bookmarks"] {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "INSERT INTO {table} (account_id,status_id,created_at,updated_at) \
             VALUES ($1,$2,now(),now())"
        )))
        .bind(VIEWER)
        .bind(ORIGINAL)
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO status_pins (account_id,status_id,created_at,updated_at) \
         VALUES ($1,$2,now(),now())",
    )
    .bind(VIEWER)
    .bind(ORIGINAL)
    .execute(&pool)
    .await
    .unwrap();

    let interactions = || account::status_interactions(&pool, VIEWER, ORIGINAL, ORIGINAL, None);
    let before = interactions().await.unwrap();
    assert!(before.favourited);
    assert!(before.bookmarked);
    assert!(before.pinned);
    assert!(before.reblogged);
    assert!(!before.muted);

    sqlx::query("UPDATE statuses SET deleted_at=now() WHERE id=$1")
        .bind(REBLOG)
        .execute(&pool)
        .await
        .unwrap();

    let after = interactions().await.unwrap();
    assert!(
        !after.reblogged,
        "reblogs is Status-classed, so a discarded reblog reads back as absent"
    );
    assert!(after.favourited);
    assert!(after.bookmarked);
    assert!(after.pinned);

    cleanup(&pool).await;
}
