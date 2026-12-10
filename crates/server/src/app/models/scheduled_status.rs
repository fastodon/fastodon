use chrono::{Duration, NaiveDateTime};
use sqlx::PgPool;

use crate::error::{AppError, AppResult};

pub const TOTAL_LIMIT: i64 = 300;
pub const DAILY_LIMIT: i64 = 25;
pub const MINIMUM_OFFSET_SECONDS: i64 = 5 * 60;

pub const COLUMNS: &str = "id, account_id, scheduled_at, params";

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct ScheduledStatus {
    pub id: i64,
    pub account_id: i64,
    pub scheduled_at: Option<NaiveDateTime>,
    pub params: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    TooSoon,
    OverTotalLimit,
    OverDailyLimit,
}

pub const MODEL_NAME: &str = "scheduled_status";

/// `ScheduledStatus#validate_future_date` adds `scheduled_statuses.too_soon` to `scheduled_at`;
/// the limit checks add their pluralized message (`count:`) to `base`.
impl crate::app::lib::validation_error_formatter::ToEntry for Error {
    fn entry(self) -> crate::app::lib::validation_error_formatter::Entry {
        use crate::app::lib::validation_error_formatter::Entry;

        match self {
            Self::TooSoon => Entry::key(MODEL_NAME, "scheduled_at", "scheduled_statuses.too_soon"),
            Self::OverTotalLimit => {
                Entry::base_message(MODEL_NAME, "scheduled_statuses.over_total_limit")
                    .counting(TOTAL_LIMIT)
            }
            Self::OverDailyLimit => {
                Entry::base_message(MODEL_NAME, "scheduled_statuses.over_daily_limit")
                    .counting(DAILY_LIMIT)
            }
        }
    }
}

pub fn validate(
    scheduled_at: Option<NaiveDateTime>,
    now: NaiveDateTime,
    total_count: i64,
    daily_count: i64,
) -> Vec<Error> {
    let mut errors = Vec::new();

    if scheduled_at.is_some_and(|at| at <= now + Duration::seconds(MINIMUM_OFFSET_SECONDS)) {
        errors.push(Error::TooSoon);
    }
    if total_count >= TOTAL_LIMIT {
        errors.push(Error::OverTotalLimit);
    }
    if daily_count >= DAILY_LIMIT {
        errors.push(Error::OverDailyLimit);
    }

    errors
}

impl ScheduledStatus {
    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM scheduled_statuses WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn find_for_account(pool: &PgPool, account_id: i64, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM scheduled_statuses WHERE id = $1 AND account_id = $2"
        )))
        .bind(id)
        .bind(account_id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn total_count(pool: &PgPool, account_id: i64) -> AppResult<i64> {
        Ok(
            sqlx::query_scalar("SELECT COUNT(*) FROM scheduled_statuses WHERE account_id = $1")
                .bind(account_id)
                .fetch_one(pool)
                .await?,
        )
    }

    pub async fn daily_count(
        pool: &PgPool,
        account_id: i64,
        scheduled_at: Option<NaiveDateTime>,
    ) -> AppResult<i64> {
        Ok(sqlx::query_scalar(
            "SELECT COUNT(*) FROM scheduled_statuses \
             WHERE account_id = $1 AND scheduled_at::date = $2::date",
        )
        .bind(account_id)
        .bind(scheduled_at)
        .fetch_one(pool)
        .await?)
    }

    pub async fn create(
        pool: &PgPool,
        account_id: i64,
        scheduled_at: Option<NaiveDateTime>,
        params: Option<&serde_json::Value>,
    ) -> AppResult<Self> {
        let now = chrono::Utc::now().naive_utc();
        let total = Self::total_count(pool, account_id).await?;
        let daily = Self::daily_count(pool, account_id, scheduled_at).await?;

        if let Some(error) = crate::app::lib::validation_error_formatter::validation_if_any(
            &validate(scheduled_at, now, total, daily),
        ) {
            return Err(error);
        }

        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO scheduled_statuses (account_id, scheduled_at, params) \
             VALUES ($1, $2, $3) RETURNING {COLUMNS}"
        )))
        .bind(account_id)
        .bind(scheduled_at)
        .bind(params)
        .fetch_one(pool)
        .await?)
    }

    pub async fn update_schedule(
        &self,
        pool: &PgPool,
        scheduled_at: Option<NaiveDateTime>,
    ) -> AppResult<Self> {
        let now = chrono::Utc::now().naive_utc();
        let total = Self::total_count(pool, self.account_id).await?;
        let daily = Self::daily_count(pool, self.account_id, scheduled_at).await?;

        if let Some(error) = crate::app::lib::validation_error_formatter::validation_if_any(
            &validate(scheduled_at, now, total, daily),
        ) {
            return Err(error);
        }

        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE scheduled_statuses SET scheduled_at = $2 WHERE id = $1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(scheduled_at)
        .fetch_one(pool)
        .await?)
    }

    pub async fn destroy(&self, pool: &PgPool) -> AppResult<()> {
        sqlx::query("UPDATE media_attachments SET scheduled_status_id = NULL WHERE scheduled_status_id = $1")
            .bind(self.id)
            .execute(pool)
            .await?;
        sqlx::query("DELETE FROM scheduled_statuses WHERE id = $1")
            .bind(self.id)
            .execute(pool)
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(seconds: i64) -> NaiveDateTime {
        chrono::DateTime::UNIX_EPOCH.naive_utc() + Duration::seconds(seconds)
    }

    #[test]
    fn the_offset_boundary_is_inclusive_so_exactly_five_minutes_is_too_soon() {
        let now = at(0);
        assert_eq!(
            validate(Some(at(MINIMUM_OFFSET_SECONDS)), now, 0, 0),
            vec![Error::TooSoon]
        );
        assert_eq!(
            validate(Some(at(MINIMUM_OFFSET_SECONDS + 1)), now, 0, 0),
            Vec::new()
        );
        assert_eq!(validate(Some(at(-1)), now, 0, 0), vec![Error::TooSoon]);
    }

    #[test]
    fn a_nil_schedule_skips_the_date_check_but_not_the_limits() {
        let now = at(0);
        assert_eq!(validate(None, now, 0, 0), Vec::new());
        assert_eq!(
            validate(None, now, TOTAL_LIMIT, DAILY_LIMIT),
            vec![Error::OverTotalLimit, Error::OverDailyLimit]
        );
    }

    #[test]
    fn the_limits_are_at_or_over_not_strictly_over() {
        let now = at(0);
        assert_eq!(
            validate(Some(at(3600)), now, TOTAL_LIMIT - 1, DAILY_LIMIT - 1),
            Vec::new()
        );
        assert_eq!(
            validate(Some(at(3600)), now, TOTAL_LIMIT, 0),
            vec![Error::OverTotalLimit]
        );
        assert_eq!(
            validate(Some(at(3600)), now, 0, DAILY_LIMIT),
            vec![Error::OverDailyLimit]
        );
    }

    #[test]
    fn the_limit_messages_carry_their_numbers() {
        use crate::app::lib::validation_error_formatter::ToEntry;

        assert_eq!(
            Error::TooSoon.message(),
            "Scheduled at date must be in the future"
        );
        assert_eq!(
            Error::OverTotalLimit.message(),
            "You have exceeded the limit of 300 scheduled posts"
        );
        assert_eq!(
            Error::OverDailyLimit.message(),
            "You have exceeded the limit of 25 scheduled posts for today"
        );
    }
}
