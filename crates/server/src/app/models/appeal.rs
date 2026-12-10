use crate::vendor::ruby_string::is_blank;
use chrono::NaiveDateTime;
use sqlx::PgPool;

use crate::error::AppResult;

pub const TEXT_LENGTH_LIMIT: usize = 2_000;

pub fn approved(approved_at: Option<i64>) -> bool {
    approved_at.is_some()
}

pub fn rejected(rejected_at: Option<i64>) -> bool {
    rejected_at.is_some()
}

pub fn pending(approved_at: Option<i64>, rejected_at: Option<i64>) -> bool {
    !approved(approved_at) && !rejected(rejected_at)
}

pub fn text_too_long(text: &str) -> bool {
    text.chars().count() > TEXT_LENGTH_LIMIT
}

pub fn too_late(strike_created_at: i64, now: i64) -> bool {
    !crate::models::account_warning::appeal_eligible(strike_created_at, now)
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Appeal {
    pub id: i64,
    pub account_id: i64,
    pub account_warning_id: i64,
    pub approved_at: Option<NaiveDateTime>,
    pub approved_by_account_id: Option<i64>,
    pub rejected_at: Option<NaiveDateTime>,
    pub rejected_by_account_id: Option<i64>,
    pub text: String,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

const COLUMNS: &str = "id, account_id, account_warning_id, approved_at, approved_by_account_id, \
                       rejected_at, rejected_by_account_id, text, created_at, updated_at";

pub const MODEL_NAME: &str = "appeal";

impl Appeal {
    pub fn is_approved(&self) -> bool {
        self.approved_at.is_some()
    }
    pub fn is_rejected(&self) -> bool {
        self.rejected_at.is_some()
    }
    pub fn is_pending(&self) -> bool {
        !self.is_approved() && !self.is_rejected()
    }

    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Option<Appeal>> {
        let row = sqlx::query_as::<_, Appeal>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM appeals WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?;
        Ok(row)
    }

    pub async fn approved(pool: &PgPool) -> AppResult<Vec<Appeal>> {
        Ok(sqlx::query_as::<_, Appeal>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM appeals WHERE approved_at IS NOT NULL ORDER BY id"
        )))
        .fetch_all(pool)
        .await?)
    }
    pub async fn rejected(pool: &PgPool) -> AppResult<Vec<Appeal>> {
        Ok(sqlx::query_as::<_, Appeal>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM appeals WHERE rejected_at IS NOT NULL ORDER BY id"
        )))
        .fetch_all(pool)
        .await?)
    }
    pub async fn pending(pool: &PgPool) -> AppResult<Vec<Appeal>> {
        Ok(sqlx::query_as::<_, Appeal>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM appeals WHERE approved_at IS NULL AND rejected_at IS NULL \
             ORDER BY id"
        )))
        .fetch_all(pool)
        .await?)
    }

    pub async fn create(
        pool: &PgPool,
        account_id: i64,
        account_warning_id: i64,
        text: &str,
    ) -> AppResult<Appeal> {
        let mut errors: Vec<crate::app::lib::validation_error_formatter::Entry> = Vec::new();

        if is_blank(text) {
            errors.push(crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "text", "blank",
            ));
        } else if text.chars().count() > TEXT_LENGTH_LIMIT {
            errors.push(
                crate::app::lib::validation_error_formatter::Entry::new(
                    MODEL_NAME, "text", "too_long",
                )
                .counting(TEXT_LENGTH_LIMIT as i64),
            );
        }

        let taken = sqlx::query_scalar::<_, i64>(
            "SELECT id FROM appeals WHERE account_warning_id = $1 LIMIT 1",
        )
        .bind(account_warning_id)
        .fetch_optional(pool)
        .await?
        .is_some();
        if taken {
            errors.push(crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "account_warning_id",
                "taken",
            ));
        }

        let strike_created_at = sqlx::query_scalar::<_, NaiveDateTime>(
            "SELECT created_at FROM account_warnings WHERE id = $1",
        )
        .bind(account_warning_id)
        .fetch_optional(pool)
        .await?;
        match strike_created_at {
            Some(created_at) => {
                if too_late(
                    created_at.and_utc().timestamp(),
                    chrono::Utc::now().timestamp(),
                ) {
                    errors.push(
                        crate::app::lib::validation_error_formatter::Entry::base_message(
                            MODEL_NAME,
                            "strikes.errors.too_late",
                        ),
                    );
                }
            }
            None => errors.push(crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "strike", "required",
            )),
        }

        if !errors.is_empty() {
            return Err(crate::app::lib::validation_error_formatter::validation(
                &errors,
            ));
        }

        let row = sqlx::query_as::<_, Appeal>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO appeals (account_id, account_warning_id, text, created_at, updated_at) \
             VALUES ($1, $2, $3, now(), now()) RETURNING {COLUMNS}"
        )))
        .bind(account_id)
        .bind(account_warning_id)
        .bind(text)
        .fetch_one(pool)
        .await?;
        Ok(row)
    }

    pub async fn approve(&mut self, pool: &PgPool, current_account_id: i64) -> AppResult<()> {
        let row = sqlx::query_as::<_, Appeal>(sqlx::AssertSqlSafe(format!(
            "UPDATE appeals SET approved_at = now(), approved_by_account_id = $1, updated_at = now() \
             WHERE id = $2 RETURNING {COLUMNS}"
        )))
        .bind(current_account_id)
        .bind(self.id)
        .fetch_one(pool)
        .await?;
        *self = row;
        Ok(())
    }

    pub async fn reject(&mut self, pool: &PgPool, current_account_id: i64) -> AppResult<()> {
        let row = sqlx::query_as::<_, Appeal>(sqlx::AssertSqlSafe(format!(
            "UPDATE appeals SET rejected_at = now(), rejected_by_account_id = $1, updated_at = now() \
             WHERE id = $2 RETURNING {COLUMNS}"
        )))
        .bind(current_account_id)
        .bind(self.id)
        .fetch_one(pool)
        .await?;
        *self = row;
        Ok(())
    }

    pub fn to_log_route_param(&self) -> i64 {
        self.account_warning_id
    }

    pub async fn to_log_human_identifier(&self, pool: &PgPool) -> AppResult<String> {
        let row: Option<(String, Option<String>)> =
            sqlx::query_as("SELECT username, domain FROM accounts WHERE id = $1")
                .bind(self.account_id)
                .fetch_optional(pool)
                .await?;
        Ok(match row {
            Some((username, Some(domain))) => format!("{username}@{domain}"),
            Some((username, None)) => username,
            None => String::new(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_requires_neither_decision() {
        assert!(pending(None, None));
        assert!(!pending(Some(1), None));
        assert!(!pending(None, Some(1)));
        assert!(!pending(Some(1), Some(1)));
    }

    #[test]
    fn too_late_tracks_the_strike_window() {
        let now = 1_000_000_000;
        let window = crate::models::account_warning::APPEAL_WINDOW_SECONDS;
        assert!(!too_late(now - window, now));
        assert!(too_late(now - window - 1, now));
    }

    #[test]
    fn length_limit_counts_characters() {
        assert!(!text_too_long(&"a".repeat(TEXT_LENGTH_LIMIT)));
        assert!(text_too_long(&"a".repeat(TEXT_LENGTH_LIMIT + 1)));
        assert!(!text_too_long(&"é".repeat(TEXT_LENGTH_LIMIT)));
    }
}
