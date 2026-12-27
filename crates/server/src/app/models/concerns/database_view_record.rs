use sqlx::PgPool;

use crate::error::AppResult;

pub fn readonly() -> bool {
    true
}

pub async fn refresh(pool: &PgPool, table_name: &'static str) -> AppResult<()> {
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "REFRESH MATERIALIZED VIEW CONCURRENTLY {table_name}"
    )))
    .execute(pool)
    .await?;
    Ok(())
}
