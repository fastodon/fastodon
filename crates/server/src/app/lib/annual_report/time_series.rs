use sqlx::PgPool;

use crate::app::lib::annual_report::source::year_as_snowflake_range;
use crate::error::AppResult;

pub const MONTH: i32 = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Point {
    pub month: i32,
    pub statuses: i64,
    pub followers: i64,
}

pub fn is_eligible() -> bool {
    true
}

pub async fn generate(pool: &PgPool, account_id: i64, year: i32) -> AppResult<Vec<Point>> {
    Ok(vec![Point {
        month: MONTH,
        statuses: statuses_this_year(pool, account_id, year).await?,
        followers: followers_this_year(pool, account_id, year).await?,
    }])
}

pub async fn statuses_this_year(pool: &PgPool, account_id: i64, year: i32) -> AppResult<i64> {
    let (first, last) = year_as_snowflake_range(year)?;
    Ok(sqlx::query_scalar(
        "SELECT COUNT(*) FROM statuses \
         WHERE statuses.account_id = $1 AND statuses.deleted_at IS NULL \
           AND statuses.id BETWEEN $2 AND $3",
    )
    .bind(account_id)
    .bind(first)
    .bind(last)
    .fetch_one(pool)
    .await?)
}

pub async fn followers_this_year(pool: &PgPool, account_id: i64, year: i32) -> AppResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT COUNT(*) FROM follows \
         WHERE follows.target_account_id = $1 \
           AND DATE_PART('year', follows.created_at) = $2",
    )
    .bind(account_id)
    .bind(f64::from(year))
    .fetch_one(pool)
    .await?)
}
