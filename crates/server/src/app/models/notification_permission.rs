use chrono::NaiveDateTime;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};

pub const COLUMNS: &str = "id, account_id, created_at, from_account_id, updated_at";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct NotificationPermission {
    pub id: i64,
    pub account_id: i64,
    pub created_at: NaiveDateTime,
    pub from_account_id: i64,
    pub updated_at: NaiveDateTime,
}

impl NotificationPermission {
    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM notification_permissions WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn exists(pool: &PgPool, account_id: i64, from_account_id: i64) -> AppResult<bool> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM notification_permissions \
             WHERE account_id = $1 AND from_account_id = $2)",
        )
        .bind(account_id)
        .bind(from_account_id)
        .fetch_one(pool)
        .await?)
    }

    pub async fn create(pool: &PgPool, account_id: i64, from_account_id: i64) -> AppResult<Self> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO notification_permissions \
             (account_id, from_account_id, created_at, updated_at) \
             VALUES ($1,$2,(now() AT TIME ZONE 'UTC'),(now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
        )))
        .bind(account_id)
        .bind(from_account_id)
        .fetch_one(pool)
        .await?)
    }
}
