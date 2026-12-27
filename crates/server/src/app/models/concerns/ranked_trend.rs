use sqlx::PgPool;

use crate::error::AppResult;

pub async fn locales(pool: &PgPool, table_name: &'static str) -> AppResult<Vec<Option<String>>> {
    Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT DISTINCT language FROM {table_name}"
    )))
    .fetch_all(pool)
    .await?)
}

pub async fn recalculate_ordered_rank(pool: &PgPool, table_name: &'static str) -> AppResult<u64> {
    Ok(sqlx::query(sqlx::AssertSqlSafe(format!(
        "UPDATE {table_name} SET rank=inner_ordered.calculated_rank FROM (\
         SELECT id,row_number() OVER (PARTITION BY language ORDER BY score DESC) AS calculated_rank \
         FROM {table_name}) inner_ordered WHERE {table_name}.id=inner_ordered.id"
    )))
    .execute(pool)
    .await?
    .rows_affected())
}

/// `RankedTrend.by_rank`.
pub async fn by_rank<T>(pool: &PgPool, table_name: &'static str, columns: &str) -> AppResult<Vec<T>>
where
    T: for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow> + Send + Unpin,
{
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {columns} FROM {table_name} ORDER BY rank DESC"
    )))
    .fetch_all(pool)
    .await?)
}

/// `RankedTrend.ranked_below(value)`.
pub async fn ranked_below<T>(
    pool: &PgPool,
    table_name: &'static str,
    columns: &str,
    value: i32,
) -> AppResult<Vec<T>>
where
    T: for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow> + Send + Unpin,
{
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {columns} FROM {table_name} WHERE rank <= $1"
    )))
    .bind(value)
    .fetch_all(pool)
    .await?)
}
