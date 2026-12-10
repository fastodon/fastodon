use chrono::NaiveDateTime;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};
use crate::policies::status_policy::StatusPolicyFacts;

use super::custom_filter::invalidate_cache;

const COLUMNS: &str = "id, created_at, updated_at, custom_filter_id, status_id";

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct CustomFilterStatus {
    pub id: i64,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
    pub custom_filter_id: i64,
    pub status_id: i64,
}

pub const MODEL_NAME: &str = "custom_filter_status";

impl CustomFilterStatus {
    pub async fn find_for_account(pool: &PgPool, account_id: i64, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(
            "SELECT custom_filter_statuses.id, custom_filter_statuses.created_at, \
                    custom_filter_statuses.updated_at, custom_filter_statuses.custom_filter_id, \
                    custom_filter_statuses.status_id \
             FROM custom_filter_statuses \
             JOIN custom_filters ON custom_filters.id = custom_filter_statuses.custom_filter_id \
             WHERE custom_filter_statuses.id = $1 AND custom_filters.account_id = $2",
        )
        .bind(id)
        .bind(account_id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn create(
        pool: &PgPool,
        redis: &mut ConnectionManager,
        custom_filter_id: i64,
        status_id: i64,
    ) -> AppResult<Self> {
        let account_id = validate_access(pool, custom_filter_id, status_id).await?;

        let row = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO custom_filter_statuses \
             (custom_filter_id, status_id, created_at, updated_at) \
             VALUES ($1, $2, now(), now()) \
             ON CONFLICT (status_id, custom_filter_id) DO NOTHING \
             RETURNING {COLUMNS}"
        )))
        .bind(custom_filter_id)
        .bind(status_id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| {
            crate::app::lib::validation_error_formatter::validation(&[
                crate::app::lib::validation_error_formatter::Entry::new(
                    MODEL_NAME,
                    "status_id",
                    "taken",
                ),
            ])
        })?;

        invalidate_cache(redis, account_id).await?;
        Ok(row)
    }

    pub async fn update(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        custom_filter_id: i64,
        status_id: i64,
    ) -> AppResult<Self> {
        let account_id = validate_access(pool, custom_filter_id, status_id).await?;
        let old_account_id: i64 =
            sqlx::query_scalar("SELECT account_id FROM custom_filters WHERE id = $1")
                .bind(self.custom_filter_id)
                .fetch_optional(pool)
                .await?
                .ok_or(AppError::NotFound)?;

        let result = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE custom_filter_statuses \
             SET custom_filter_id = $2, status_id = $3, updated_at = now() \
             WHERE id = $1 \
             RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(custom_filter_id)
        .bind(status_id)
        .fetch_one(pool)
        .await;

        let row = match result {
            Ok(row) => row,
            Err(sqlx::Error::Database(error))
                if error.constraint()
                    == Some("index_custom_filter_statuses_on_status_id_and_custom_filter_id") =>
            {
                return Err(crate::app::lib::validation_error_formatter::validation(&[
                    crate::app::lib::validation_error_formatter::Entry::new(
                        MODEL_NAME,
                        "status_id",
                        "taken",
                    ),
                ]));
            }
            Err(error) => return Err(error.into()),
        };

        invalidate_cache(redis, old_account_id).await?;
        if account_id != old_account_id {
            invalidate_cache(redis, account_id).await?;
        }
        Ok(row)
    }

    pub async fn destroy(&self, pool: &PgPool, redis: &mut ConnectionManager) -> AppResult<()> {
        let account_id: i64 =
            sqlx::query_scalar("SELECT account_id FROM custom_filters WHERE id = $1")
                .bind(self.custom_filter_id)
                .fetch_optional(pool)
                .await?
                .ok_or(AppError::NotFound)?;

        sqlx::query("DELETE FROM custom_filter_statuses WHERE id = $1")
            .bind(self.id)
            .execute(pool)
            .await?;

        invalidate_cache(redis, account_id).await
    }
}

async fn validate_access(pool: &PgPool, custom_filter_id: i64, status_id: i64) -> AppResult<i64> {
    let account_id: i64 = sqlx::query_scalar("SELECT account_id FROM custom_filters WHERE id = $1")
        .bind(custom_filter_id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| {
            crate::app::lib::validation_error_formatter::validation(&[
                crate::app::lib::validation_error_formatter::Entry::new(
                    MODEL_NAME,
                    "custom_filter",
                    "required",
                ),
            ])
        })?;

    let policy = match StatusPolicyFacts::load(pool, status_id, Some(account_id)).await {
        Ok(policy) => policy,
        Err(AppError::NotFound) => {
            return Err(crate::app::lib::validation_error_formatter::validation(&[
                crate::app::lib::validation_error_formatter::Entry::new(
                    MODEL_NAME, "status", "required",
                ),
            ]));
        }
        Err(error) => return Err(error),
    };

    if !policy.show() {
        return Err(crate::app::lib::validation_error_formatter::validation(&[
            crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "status_id",
                "invalid",
            ),
        ]));
    }

    Ok(account_id)
}
