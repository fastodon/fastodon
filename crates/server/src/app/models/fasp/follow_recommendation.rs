use chrono::{DateTime, Duration, NaiveDateTime, Utc};
use sqlx::PgPool;

use crate::error::{AppError, AppResult};

pub const COLUMNS: &str = "id, created_at, recommended_account_id, requesting_account_id, \
                           updated_at";

pub fn max_age() -> Duration {
    Duration::days(1)
}

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct FollowRecommendation {
    pub id: i64,
    pub created_at: NaiveDateTime,
    pub recommended_account_id: i64,
    pub requesting_account_id: i64,
    pub updated_at: NaiveDateTime,
}

impl FollowRecommendation {
    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM fasp_follow_recommendations WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn outdated_ids(pool: &PgPool, now: DateTime<Utc>) -> AppResult<Vec<i64>> {
        let cutoff = now
            .checked_sub_signed(max_age())
            .map(|boundary| boundary.naive_utc());
        let Some(cutoff) = cutoff else {
            return Ok(Vec::new());
        };
        Ok(sqlx::query_scalar(
            "SELECT id FROM fasp_follow_recommendations WHERE created_at < $1 ORDER BY id",
        )
        .bind(cutoff)
        .fetch_all(pool)
        .await?)
    }

    pub async fn create(
        pool: &PgPool,
        requesting_account_id: i64,
        recommended_account_id: i64,
    ) -> AppResult<Self> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO fasp_follow_recommendations \
             (requesting_account_id, recommended_account_id, created_at, updated_at) \
             VALUES ($1,$2,(now() AT TIME ZONE 'UTC'),(now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
        )))
        .bind(requesting_account_id)
        .bind(recommended_account_id)
        .fetch_one(pool)
        .await?)
    }
}
