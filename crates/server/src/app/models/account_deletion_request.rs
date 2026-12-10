use chrono::{Duration, NaiveDateTime};
use sqlx::PgPool;

use crate::error::{AppError, AppResult};

pub fn delay_to_deletion() -> Duration {
    Duration::days(30)
}

pub const COLUMNS: &str = "id, account_id, created_at, updated_at";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct AccountDeletionRequest {
    pub id: i64,
    pub account_id: i64,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

impl AccountDeletionRequest {
    pub fn due_at(&self) -> Option<NaiveDateTime> {
        self.created_at.checked_add_signed(delay_to_deletion())
    }

    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM account_deletion_requests WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn find_by_account(pool: &PgPool, account_id: i64) -> AppResult<Option<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM account_deletion_requests WHERE account_id = $1"
        )))
        .bind(account_id)
        .fetch_optional(pool)
        .await?)
    }
}
