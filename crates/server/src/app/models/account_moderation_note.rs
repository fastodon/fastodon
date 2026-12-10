use crate::vendor::ruby_string::is_blank;
use chrono::NaiveDateTime;
use sqlx::PgPool;

use crate::app::lib::validation_error_formatter::ToEntry;
use crate::error::{AppError, AppResult};

pub const CONTENT_SIZE_LIMIT: usize = 2_000;

pub const COLUMNS: &str = "id, account_id, content, created_at, target_account_id, updated_at";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct AccountModerationNote {
    pub id: i64,
    pub account_id: i64,
    pub content: String,
    pub created_at: NaiveDateTime,
    pub target_account_id: i64,
    pub updated_at: NaiveDateTime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    ContentBlank,
    ContentTooLong,
}

pub const MODEL_NAME: &str = "account_moderation_note";

impl crate::app::lib::validation_error_formatter::ToEntry for Error {
    fn entry(self) -> crate::app::lib::validation_error_formatter::Entry {
        match self {
            Self::ContentBlank => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "content", "blank",
            ),
            Self::ContentTooLong => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "content", "too_long",
            )
            .counting(CONTENT_SIZE_LIMIT as i64),
        }
    }
}

pub fn validate(content: Option<&str>) -> Vec<Error> {
    let mut errors = Vec::new();
    if content.is_none_or(is_blank) {
        errors.push(Error::ContentBlank);
    }
    if content.is_some_and(|content| content.chars().count() > CONTENT_SIZE_LIMIT) {
        errors.push(Error::ContentTooLong);
    }
    errors
}

impl AccountModerationNote {
    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM account_moderation_notes WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn chronological(pool: &PgPool, target_account_id: i64) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM account_moderation_notes \
             WHERE target_account_id = $1 ORDER BY id ASC"
        )))
        .bind(target_account_id)
        .fetch_all(pool)
        .await?)
    }

    pub async fn create(
        pool: &PgPool,
        account_id: i64,
        target_account_id: i64,
        content: &str,
    ) -> AppResult<Self> {
        if let Some(error) = validate(Some(content)).first() {
            return Err(crate::app::lib::validation_error_formatter::validation(&[
                error.entry(),
            ]));
        }
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO account_moderation_notes \
             (account_id, target_account_id, content, created_at, updated_at) \
             VALUES ($1,$2,$3,(now() AT TIME ZONE 'UTC'),(now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
        )))
        .bind(account_id)
        .bind(target_account_id)
        .bind(content)
        .fetch_one(pool)
        .await?)
    }

    pub async fn destroy(&self, pool: &PgPool) -> AppResult<()> {
        sqlx::query("DELETE FROM account_moderation_notes WHERE id = $1")
            .bind(self.id)
            .execute(pool)
            .await?;
        Ok(())
    }
}
