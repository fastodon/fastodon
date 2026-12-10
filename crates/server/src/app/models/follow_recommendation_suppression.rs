use chrono::NaiveDateTime;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};

pub const COLUMNS: &str = "id, account_id, created_at, updated_at";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct FollowRecommendationSuppression {
    pub id: i64,
    pub account_id: i64,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

impl FollowRecommendationSuppression {
    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM follow_recommendation_suppressions WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn create(pool: &PgPool, account_id: i64) -> AppResult<Self> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO follow_recommendation_suppressions (account_id, created_at, updated_at) \
             VALUES ($1,(now() AT TIME ZONE 'UTC'),(now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
        )))
        .bind(account_id)
        .fetch_one(pool)
        .await?)
    }

    pub async fn destroy(&self, pool: &PgPool) -> AppResult<()> {
        sqlx::query("DELETE FROM follow_recommendation_suppressions WHERE id = $1")
            .bind(self.id)
            .execute(pool)
            .await?;
        Ok(())
    }
}
