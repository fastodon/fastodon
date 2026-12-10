use chrono::NaiveDateTime;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};
use crate::models::status::{StatusRow, Visibility};
use crate::validators::status_pin::{self, Error};

pub const COLUMNS: &str = "id, account_id, status_id, created_at, updated_at";

#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::FromRow)]
pub struct StatusPin {
    pub id: i64,
    pub account_id: i64,
    pub status_id: i64,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

pub const MODEL_NAME: &str = "status_pin";

impl crate::app::lib::validation_error_formatter::ToEntry for Error {
    fn entry(self) -> crate::app::lib::validation_error_formatter::Entry {
        let key = match self {
            Error::Reblog => "statuses.pin_errors.reblog",
            Error::Ownership => "statuses.pin_errors.ownership",
            Error::Direct => "statuses.pin_errors.direct",
            Error::Limit => "statuses.pin_errors.limit",
        };
        crate::app::lib::validation_error_formatter::Entry::base_message(MODEL_NAME, key)
    }
}

pub fn validation_error(errors: &[Error]) -> Option<AppError> {
    crate::app::lib::validation_error_formatter::validation_if_any(errors)
}

impl StatusPin {
    pub async fn find_by_pair(
        pool: &PgPool,
        account_id: i64,
        status_id: i64,
    ) -> AppResult<Option<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM status_pins WHERE account_id = $1 AND status_id = $2"
        )))
        .bind(account_id)
        .bind(status_id)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn count_for_account(pool: &PgPool, account_id: i64) -> AppResult<i64> {
        Ok(
            sqlx::query_scalar("SELECT COUNT(*) FROM status_pins WHERE account_id = $1")
                .bind(account_id)
                .fetch_one(pool)
                .await?,
        )
    }

    pub async fn create(pool: &PgPool, account_id: i64, status_id: i64) -> AppResult<Self> {
        let Some(status) = StatusRow::find_by_id(pool, status_id).await? else {
            return Err(crate::app::lib::validation_error_formatter::validation(&[
                crate::app::lib::validation_error_formatter::Entry::new(
                    MODEL_NAME, "status", "required",
                ),
            ]));
        };
        let account = crate::models::account::find(pool, account_id).await?;
        let pin_count = Self::count_for_account(pool, account_id).await?;

        let errors = status_pin::validate(
            status.reblog_of_id.is_some(),
            account_id,
            status.account_id,
            Visibility::from_i32(status.visibility) == Some(Visibility::Direct),
            pin_count,
            account.is_local(),
        );
        if let Some(error) = validation_error(&errors) {
            return Err(error);
        }

        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO status_pins (account_id, status_id, created_at, updated_at) \
             VALUES ($1, $2, (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
        )))
        .bind(account_id)
        .bind(status_id)
        .fetch_one(pool)
        .await?)
    }

    pub async fn destroy(&self, pool: &PgPool, redis: &mut ConnectionManager) -> AppResult<()> {
        sqlx::query("DELETE FROM status_pins WHERE id = $1")
            .bind(self.id)
            .execute(pool)
            .await?;

        let status = StatusRow::find_by_id(pool, self.status_id).await?;
        if !self.account_matches_status_account(status.as_ref()) {
            return Ok(());
        }
        let account = crate::models::account::find(pool, self.account_id).await?;
        if !account.is_local() {
            return Ok(());
        }
        let Some(status) = status else {
            return Ok(());
        };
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
                crate::models::account_statuses_cleanup_policy::Action::Unpin,
            )
            .await
    }

    pub fn account_matches_status_account(&self, status: Option<&StatusRow>) -> bool {
        status.map(|status| status.account_id) == Some(self.account_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::lib::validation_error_formatter::ToEntry;

    #[test]
    fn every_validator_error_maps_to_its_own_message() {
        let messages: Vec<String> = [Error::Reblog, Error::Ownership, Error::Direct, Error::Limit]
            .into_iter()
            .map(ToEntry::message)
            .collect();
        let mut unique = messages.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), messages.len());
    }

    #[test]
    fn several_errors_are_joined_in_the_order_the_validator_added_them() {
        assert!(validation_error(&[]).is_none());
        let error = validation_error(&[Error::Reblog, Error::Direct]).unwrap();
        assert_eq!(
            error.to_string(),
            "Validation failed: A boost cannot be pinned, Posts that are only visible to mentioned users cannot be pinned"
        );
    }

    #[test]
    fn a_missing_status_does_not_match_the_pinning_account() {
        let pin = StatusPin {
            id: 1,
            account_id: 2,
            status_id: 3,
            created_at: NaiveDateTime::default(),
            updated_at: NaiveDateTime::default(),
        };
        assert!(!pin.account_matches_status_account(None));
    }
}
