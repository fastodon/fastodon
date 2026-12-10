use sqlx::PgPool;

use crate::error::{AppError, AppResult};

pub fn readonly() -> bool {
    true
}

pub async fn refresh(pool: &PgPool, table_name: &str) -> AppResult<()> {
    let table_name = match table_name {
        "account_summaries" => "account_summaries",
        "global_follow_recommendations" => "global_follow_recommendations",
        "instances" => "instances",
        "user_ips" => "user_ips",
        _ => return Err(AppError::Validation("Table name is invalid".to_owned())),
    };
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "REFRESH MATERIALIZED VIEW CONCURRENTLY {table_name}"
    )))
    .execute(pool)
    .await?;
    Ok(())
}
