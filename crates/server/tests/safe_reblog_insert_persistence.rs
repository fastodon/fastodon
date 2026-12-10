use mastodon::error::AppError;
use mastodon::models::status::{NewStatus, StatusRow, Visibility};
use sqlx::PgPool;

const ACCOUNT_ID: i64 = 9_673_021_001;
const SOURCE_ID: i64 = 9_673_021_002;

async fn connect() -> Option<(PgPool, redis::aio::ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379/5").await
}

async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM statuses WHERE account_id=$1")
        .bind(ACCOUNT_ID)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM account_stats WHERE account_id=$1")
        .bind(ACCOUNT_ID)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id=$1")
        .bind(ACCOUNT_ID)
        .execute(pool)
        .await;
}

#[tokio::test]
async fn reblog_insert_rejects_a_discarded_source_atomically() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    cleanup(&pool).await;
    sqlx::query(
        "INSERT INTO accounts (id,username,created_at,updated_at) VALUES ($1,'safe-reblog-insert',now(),now())",
    )
    .bind(ACCOUNT_ID)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO statuses (id,account_id,text,deleted_at,created_at,updated_at) VALUES ($1,$2,'source',now(),now(),now())",
    )
    .bind(SOURCE_ID)
    .bind(ACCOUNT_ID)
    .execute(&pool)
    .await
    .unwrap();

    let error = StatusRow::create(
        &pool,
        &mut redis,
        NewStatus {
            account_id: ACCOUNT_ID,
            reblog_of_id: Some(SOURCE_ID),
            visibility: Visibility::Public.as_i32(),
            ..NewStatus::default()
        },
    )
    .await
    .unwrap_err();
    assert!(
        matches!(error, AppError::Internal(message) if message == format!("(reblog_of_id)=({SOURCE_ID}) is not present in table \"statuses\""))
    );
    let count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM statuses WHERE account_id=$1 AND reblog_of_id=$2")
            .bind(ACCOUNT_ID)
            .bind(SOURCE_ID)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(count, 0);
    cleanup(&pool).await;
}
