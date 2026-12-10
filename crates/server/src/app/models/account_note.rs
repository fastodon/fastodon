use chrono::NaiveDateTime;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::lib::validation_error_formatter::ToEntry;
use crate::error::{AppError, AppResult};

pub const COMMENT_SIZE_LIMIT: usize = 2_000;

pub const COLUMNS: &str = "id, account_id, comment, created_at, target_account_id, updated_at";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct AccountNote {
    pub id: i64,
    pub account_id: i64,
    pub comment: String,
    pub created_at: NaiveDateTime,
    pub target_account_id: i64,
    pub updated_at: NaiveDateTime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    AccountTaken,
    CommentTooLong,
}

pub const MODEL_NAME: &str = "account_note";

impl crate::app::lib::validation_error_formatter::ToEntry for Error {
    fn entry(self) -> crate::app::lib::validation_error_formatter::Entry {
        match self {
            Self::AccountTaken => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "account_id",
                "taken",
            ),
            Self::CommentTooLong => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "comment", "too_long",
            )
            .counting(COMMENT_SIZE_LIMIT as i64),
        }
    }
}

pub fn validate(comment: Option<&str>, account_taken: bool) -> Vec<Error> {
    let mut errors = Vec::new();
    if account_taken {
        errors.push(Error::AccountTaken);
    }
    if comment.is_some_and(|comment| comment.chars().count() > COMMENT_SIZE_LIMIT) {
        errors.push(Error::CommentTooLong);
    }
    errors
}

impl AccountNote {
    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM account_notes WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn find_by_pair(
        pool: &PgPool,
        account_id: i64,
        target_account_id: i64,
    ) -> AppResult<Option<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM account_notes \
             WHERE account_id = $1 AND target_account_id = $2"
        )))
        .bind(account_id)
        .bind(target_account_id)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn upsert(
        pool: &PgPool,
        redis: &mut ConnectionManager,
        account_id: i64,
        target_account_id: i64,
        comment: &str,
    ) -> AppResult<Self> {
        if let Some(error) = validate(Some(comment), false).first() {
            return Err(crate::app::lib::validation_error_formatter::validation(&[
                error.entry(),
            ]));
        }
        let row = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO account_notes (account_id, target_account_id, comment, created_at, updated_at) \
             VALUES ($1,$2,$3,(now() AT TIME ZONE 'UTC'),(now() AT TIME ZONE 'UTC')) \
             ON CONFLICT (account_id, target_account_id) \
             DO UPDATE SET comment = EXCLUDED.comment, updated_at = (now() AT TIME ZONE 'UTC') \
             RETURNING {COLUMNS}"
        )))
        .bind(account_id)
        .bind(target_account_id)
        .bind(comment)
        .fetch_one(pool)
        .await?;
        crate::models::concerns::relationship_cacheable::remove_relationship_cache(
            redis,
            account_id,
            target_account_id,
        )
        .await?;
        Ok(row)
    }

    pub async fn destroy(&self, pool: &PgPool, redis: &mut ConnectionManager) -> AppResult<()> {
        sqlx::query("DELETE FROM account_notes WHERE id = $1")
            .bind(self.id)
            .execute(pool)
            .await?;
        crate::models::concerns::relationship_cacheable::remove_relationship_cache(
            redis,
            self.account_id,
            self.target_account_id,
        )
        .await?;
        Ok(())
    }
}
