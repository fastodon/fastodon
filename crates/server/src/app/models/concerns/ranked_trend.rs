use sqlx::PgPool;

use crate::error::{AppError, AppResult};

fn table_name(table_name: &str) -> AppResult<&'static str> {
    match table_name {
        "preview_card_trends" => Ok("preview_card_trends"),
        "status_trends" => Ok("status_trends"),
        "tag_trends" => Ok("tag_trends"),
        _ => Err(AppError::Validation("Table name is invalid".to_owned())),
    }
}

pub async fn locales(pool: &PgPool, table_name_value: &str) -> AppResult<Vec<Option<String>>> {
    let table_name = table_name(table_name_value)?;
    Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT DISTINCT language FROM {table_name}"
    )))
    .fetch_all(pool)
    .await?)
}

pub async fn recalculate_ordered_rank(pool: &PgPool, table_name_value: &str) -> AppResult<u64> {
    let table_name = table_name(table_name_value)?;
    Ok(sqlx::query(sqlx::AssertSqlSafe(format!(
        "UPDATE {table_name} SET rank=inner_ordered.calculated_rank FROM (\
         SELECT id,row_number() OVER (PARTITION BY language ORDER BY score DESC) AS calculated_rank \
         FROM {table_name}) inner_ordered WHERE {table_name}.id=inner_ordered.id"
    )))
    .execute(pool)
    .await?
    .rows_affected())
}
