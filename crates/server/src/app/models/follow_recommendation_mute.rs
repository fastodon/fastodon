use chrono::NaiveDateTime;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};

pub const COLUMNS: &str = "id, created_at, updated_at, account_id, target_account_id";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct FollowRecommendationMute {
    pub id: i64,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
    pub account_id: i64,
    pub target_account_id: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    TargetAccountTaken,
}

pub const MODEL_NAME: &str = "follow_recommendation_mute";

impl crate::app::lib::validation_error_formatter::ToEntry for Error {
    fn entry(self) -> crate::app::lib::validation_error_formatter::Entry {
        match self {
            Self::TargetAccountTaken => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "target_account_id",
                "taken",
            ),
        }
    }
}

impl FollowRecommendationMute {
    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM follow_recommendation_mutes WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn create(
        pool: &PgPool,
        redis: &mut ConnectionManager,
        account_id: i64,
        target_account_id: i64,
    ) -> AppResult<Option<Self>> {
        let existing: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM follow_recommendation_mutes \
             WHERE account_id = $1 AND target_account_id = $2)",
        )
        .bind(account_id)
        .bind(target_account_id)
        .fetch_one(pool)
        .await?;
        if existing {
            return Ok(None);
        }

        let row = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO follow_recommendation_mutes \
             (account_id, target_account_id, created_at, updated_at) \
             VALUES ($1,$2,(now() AT TIME ZONE 'UTC'),(now() AT TIME ZONE 'UTC')) \
             ON CONFLICT DO NOTHING RETURNING {COLUMNS}"
        )))
        .bind(account_id)
        .bind(target_account_id)
        .fetch_optional(pool)
        .await?;

        crate::models::concerns::relationship_cacheable::invalidate_follow_recommendations_cache(
            redis, account_id,
        )
        .await?;
        Ok(row)
    }
}
