use chrono::NaiveDateTime;
use sqlx::PgPool;

use crate::error::AppResult;

pub const COLUMNS: &str = "id, account_id, status_id, silent, created_at, updated_at";

#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::FromRow)]
pub struct Mention {
    pub id: i64,
    pub account_id: i64,
    pub status_id: i64,
    pub silent: bool,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

pub const MODEL_NAME: &str = "mention";

impl Mention {
    pub async fn find_by_pair(
        pool: &PgPool,
        account_id: i64,
        status_id: i64,
    ) -> AppResult<Option<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM mentions WHERE account_id = $1 AND status_id = $2"
        )))
        .bind(account_id)
        .bind(status_id)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn for_status(pool: &PgPool, status_id: i64) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM mentions WHERE status_id = $1 ORDER BY id ASC"
        )))
        .bind(status_id)
        .fetch_all(pool)
        .await?)
    }

    pub async fn active_for_status(pool: &PgPool, status_id: i64) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM mentions WHERE status_id = $1 AND silent = FALSE \
             ORDER BY id ASC"
        )))
        .bind(status_id)
        .fetch_all(pool)
        .await?)
    }

    /// `status.active_mentions.pluck(:account_id)`.
    pub async fn active_account_ids(pool: &PgPool, status_id: i64) -> AppResult<Vec<i64>> {
        Ok(sqlx::query_scalar::<_, i64>(
            "SELECT account_id FROM mentions WHERE status_id = $1 AND silent = FALSE ORDER BY id",
        )
        .bind(status_id)
        .fetch_all(pool)
        .await?)
    }

    pub async fn silent_for_status(pool: &PgPool, status_id: i64) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM mentions WHERE status_id = $1 AND silent = TRUE \
             ORDER BY id ASC"
        )))
        .bind(status_id)
        .fetch_all(pool)
        .await?)
    }

    pub async fn create(
        pool: &PgPool,
        account_id: i64,
        status_id: i64,
        silent: bool,
    ) -> AppResult<Self> {
        if Self::find_by_pair(pool, account_id, status_id)
            .await?
            .is_some()
        {
            return Err(crate::app::lib::validation_error_formatter::error(
                MODEL_NAME,
                "account_id",
                "taken",
            ));
        }

        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO mentions (account_id, status_id, silent, created_at, updated_at) \
             VALUES ($1, $2, $3, (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
        )))
        .bind(account_id)
        .bind(status_id)
        .bind(silent)
        .fetch_one(pool)
        .await?)
    }

    pub async fn destroy(&self, pool: &PgPool) -> AppResult<()> {
        if let Some(notification) =
            crate::models::notification::NotificationRow::find_by_activity(pool, "Mention", self.id)
                .await?
        {
            notification.destroy(pool).await?;
        }

        sqlx::query("DELETE FROM mentions WHERE id = $1")
            .bind(self.id)
            .execute(pool)
            .await?;
        Ok(())
    }

    pub async fn account_username(&self, pool: &PgPool) -> AppResult<String> {
        Ok(crate::models::account::find(pool, self.account_id)
            .await?
            .username)
    }

    pub async fn account_acct(&self, pool: &PgPool) -> AppResult<String> {
        let account = crate::models::account::find(pool, self.account_id).await?;
        Ok(account.decision(false).acct())
    }
}
