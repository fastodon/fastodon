use mastodon::app::lib::annual_report_archetype::{generate_for_account, Archetype};
use mastodon::support::snowflake::id_at_seconds;
use sqlx::postgres::PgPoolOptions;
use std::time::Duration;

#[tokio::test]
async fn database_counts_drive_the_archetype() {
    const ACCOUNT: i64 = 9_685_000_001;
    const REMOTE: i64 = 9_685_000_002;
    const YEAR: i32 = 2024;
    let database_url = std::env::var("TEST_DATABASE_URL")
        .unwrap_or_else(|_| "postgresql://localhost/mastodon_test".to_owned());
    let Ok(pool) = PgPoolOptions::new()
        .acquire_timeout(Duration::from_secs(2))
        .connect(&database_url)
        .await
    else {
        return;
    };
    let base = id_at_seconds(1_719_792_000);

    let _ = sqlx::query("DELETE FROM statuses WHERE account_id=ANY($1)")
        .bind([ACCOUNT, REMOTE])
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id=ANY($1)")
        .bind([ACCOUNT, REMOTE])
        .execute(&pool)
        .await;
    for (id, username) in [(ACCOUNT, "annual-local"), (REMOTE, "annual-remote")] {
        sqlx::query(
            "INSERT INTO accounts (id,username,created_at,updated_at) VALUES ($1,$2,now(),now())",
        )
        .bind(id)
        .bind(username)
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO statuses (id,account_id,text,visibility,reply,created_at,updated_at) \
         SELECT $1+i,$2,'',0,FALSE,now(),now() FROM generate_series(1,33) i",
    )
    .bind(base)
    .bind(ACCOUNT)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO statuses (id,account_id,text,visibility,reply,created_at,updated_at) \
         SELECT $1+100+i,$2,'',0,FALSE,now(),now() FROM generate_series(1,81) i",
    )
    .bind(base)
    .bind(REMOTE)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO statuses \
         (id,account_id,text,visibility,reply,reblog_of_id,created_at,updated_at) \
         SELECT $1+200+i,$2,'',0,FALSE,$1+100+i,now(),now() \
         FROM generate_series(1,81) i",
    )
    .bind(base)
    .bind(ACCOUNT)
    .execute(&pool)
    .await
    .unwrap();

    assert_eq!(
        generate_for_account(&pool, ACCOUNT, YEAR).await.unwrap(),
        Archetype::Booster
    );

    sqlx::query("DELETE FROM statuses WHERE account_id=ANY($1)")
        .bind([ACCOUNT, REMOTE])
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM accounts WHERE id=ANY($1)")
        .bind([ACCOUNT, REMOTE])
        .execute(&pool)
        .await
        .unwrap();
}
