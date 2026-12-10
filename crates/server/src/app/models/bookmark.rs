use chrono::NaiveDateTime;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::error::AppResult;
use crate::models::status::StatusRow;

pub const COLUMNS: &str = "id, account_id, status_id, created_at, updated_at";

#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::FromRow)]
pub struct Bookmark {
    pub id: i64,
    pub account_id: i64,
    pub status_id: i64,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

pub fn bookmarked_status_id(status: &StatusRow) -> i64 {
    status.reblog_of_id.unwrap_or(status.id)
}

pub const MODEL_NAME: &str = "bookmark";

impl Bookmark {
    pub async fn find_by_pair(
        pool: &PgPool,
        account_id: i64,
        status_id: i64,
    ) -> AppResult<Option<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM bookmarks WHERE account_id = $1 AND status_id = $2"
        )))
        .bind(account_id)
        .bind(status_id)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn create(
        pool: &PgPool,
        redis: &mut ConnectionManager,
        account_id: i64,
        status_id: i64,
    ) -> AppResult<Self> {
        let Some(requested) = StatusRow::find_by_id(pool, status_id).await? else {
            return Err(crate::app::lib::validation_error_formatter::validation(&[
                crate::app::lib::validation_error_formatter::Entry::new(
                    MODEL_NAME, "status", "required",
                ),
            ]));
        };
        let target_id = bookmarked_status_id(&requested);

        if Self::find_by_pair(pool, account_id, target_id)
            .await?
            .is_some()
        {
            return Err(crate::app::lib::validation_error_formatter::validation(&[
                crate::app::lib::validation_error_formatter::Entry::new(
                    MODEL_NAME,
                    "status_id",
                    "taken",
                ),
            ]));
        }

        let record = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO bookmarks (account_id, status_id, created_at, updated_at) \
             VALUES ($1, $2, (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
        )))
        .bind(account_id)
        .bind(target_id)
        .fetch_one(pool)
        .await?;
        super::concerns::status::search_concern::queue_index(
            redis,
            crate::app::chewy::Index::Statuses,
            record.status_id,
        )
        .await?;
        Ok(record)
    }

    pub async fn destroy(&self, pool: &PgPool, redis: &mut ConnectionManager) -> AppResult<()> {
        sqlx::query("DELETE FROM bookmarks WHERE id = $1")
            .bind(self.id)
            .execute(pool)
            .await?;

        let status = StatusRow::find_by_id(pool, self.status_id).await?;
        self.invalidate_cleanup_info(pool, redis, status.as_ref())
            .await?;
        super::concerns::status::search_concern::queue_index(
            redis,
            crate::app::chewy::Index::Statuses,
            self.status_id,
        )
        .await
    }

    async fn invalidate_cleanup_info(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        status: Option<&StatusRow>,
    ) -> AppResult<()> {
        let Some(status) = status else {
            return Ok(());
        };
        if status.account_id != self.account_id {
            return Ok(());
        }
        let account = crate::models::account::find(pool, self.account_id).await?;
        if !account.is_local() {
            return Ok(());
        }
        let Some(policy) =
            crate::models::account_statuses_cleanup_policy::CleanupPolicyRow::for_account(
                pool,
                self.account_id,
            )
            .await?
            .into_iter()
            .next()
        else {
            return Ok(());
        };
        policy
            .invalidate_last_inspected_runtime(
                redis,
                status.id,
                status.account_id,
                crate::models::account_statuses_cleanup_policy::Action::Unbookmark,
            )
            .await
    }
}
