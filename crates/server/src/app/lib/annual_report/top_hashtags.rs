use sqlx::PgPool;

use crate::app::lib::annual_report::source::year_as_snowflake_range;
use crate::error::AppResult;

pub const MINIMUM_TAGGINGS: i64 = 1;
pub const SET_SIZE: i64 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopHashtag {
    pub name: String,
    pub count: i64,
}

pub async fn is_eligible(pool: &PgPool, account_id: i64, year: i32) -> AppResult<bool> {
    let (first, last) = year_as_snowflake_range(year)?;
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(\
           SELECT 1 FROM statuses \
           JOIN statuses_tags ON statuses_tags.status_id = statuses.id \
           WHERE statuses.account_id = $1 AND statuses.deleted_at IS NULL \
             AND statuses.id BETWEEN $2 AND $3)",
    )
    .bind(account_id)
    .bind(first)
    .bind(last)
    .fetch_one(pool)
    .await?)
}

pub async fn generate(pool: &PgPool, account_id: i64, year: i32) -> AppResult<Vec<TopHashtag>> {
    let (first, last) = year_as_snowflake_range(year)?;
    let rows: Vec<(String, i64)> = sqlx::query_as(
        "SELECT COALESCE(tags.display_name, tags.name) AS name, COUNT(*) AS taggings \
         FROM tags \
         JOIN statuses_tags ON statuses_tags.tag_id = tags.id \
         JOIN statuses ON statuses.id = statuses_tags.status_id \
         WHERE statuses.id IN (\
           SELECT statuses.id FROM statuses \
           WHERE statuses.account_id = $1 AND statuses.deleted_at IS NULL \
             AND statuses.id BETWEEN $2 AND $3) \
         GROUP BY COALESCE(tags.display_name, tags.name) \
         HAVING COUNT(*) > $4 \
         ORDER BY COUNT(*) DESC \
         LIMIT $5",
    )
    .bind(account_id)
    .bind(first)
    .bind(last)
    .bind(MINIMUM_TAGGINGS)
    .bind(SET_SIZE)
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(|(name, count)| TopHashtag { name, count })
        .collect())
}
