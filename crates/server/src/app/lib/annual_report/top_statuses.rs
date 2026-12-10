use sqlx::PgPool;

use crate::app::lib::annual_report::source::year_as_snowflake_range;
use crate::error::AppResult;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TopStatuses {
    pub by_reblogs: Option<String>,
    pub by_favourites: Option<String>,
    pub by_replies: Option<String>,
}

pub async fn is_eligible(pool: &PgPool, account_id: i64, year: i32) -> AppResult<bool> {
    let (first, last) = year_as_snowflake_range(year)?;
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(\
           SELECT 1 FROM statuses \
           WHERE statuses.account_id = $1 AND statuses.deleted_at IS NULL \
             AND statuses.id BETWEEN $2 AND $3 \
             AND statuses.visibility IN (0, 1))",
    )
    .bind(account_id)
    .bind(first)
    .bind(last)
    .fetch_one(pool)
    .await?)
}

pub async fn generate(pool: &PgPool, account_id: i64, year: i32) -> AppResult<TopStatuses> {
    Ok(TopStatuses {
        by_reblogs: most_reblogged_status(pool, account_id, year)
            .await?
            .map(|id| id.to_string()),
        by_favourites: None,
        by_replies: None,
    })
}

pub async fn most_reblogged_status(
    pool: &PgPool,
    account_id: i64,
    year: i32,
) -> AppResult<Option<i64>> {
    let (first, last) = year_as_snowflake_range(year)?;
    Ok(sqlx::query_scalar(
        "SELECT statuses.id FROM statuses \
         JOIN status_stats ON status_stats.status_id = statuses.id \
         WHERE statuses.account_id = $1 AND statuses.deleted_at IS NULL \
           AND statuses.id BETWEEN $2 AND $3 \
           AND statuses.visibility IN (0, 1) \
         ORDER BY status_stats.reblogs_count DESC \
         LIMIT 1",
    )
    .bind(account_id)
    .bind(first)
    .bind(last)
    .fetch_optional(pool)
    .await?)
}
