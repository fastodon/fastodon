use chrono::NaiveDateTime;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};

pub const COLUMNS: &str = "id, account_id, created_at, followers_count, following_count, \
                           last_status_at, statuses_count, updated_at";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct AccountStat {
    pub id: i64,
    pub account_id: i64,
    pub created_at: NaiveDateTime,
    pub followers_count: i64,
    pub following_count: i64,
    pub last_status_at: Option<NaiveDateTime>,
    pub statuses_count: i64,
    pub updated_at: NaiveDateTime,
}

impl AccountStat {
    pub fn following_count(&self) -> i64 {
        self.following_count.max(0)
    }

    pub fn followers_count(&self) -> i64 {
        self.followers_count.max(0)
    }

    pub fn statuses_count(&self) -> i64 {
        self.statuses_count.max(0)
    }

    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM account_stats WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn find_by_account(pool: &PgPool, account_id: i64) -> AppResult<Option<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM account_stats WHERE account_id = $1"
        )))
        .bind(account_id)
        .fetch_optional(pool)
        .await?)
    }
}
