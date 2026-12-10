use chrono::NaiveDateTime;
use sqlx::PgPool;

use crate::app::lib::validation_error_formatter::ToEntry;
use crate::error::{AppError, AppResult};

pub const COLUMNS: &str = "id, created_at, provider, uid, updated_at, user_id";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Identity {
    pub id: i64,
    pub created_at: NaiveDateTime,
    pub provider: String,
    pub uid: String,
    pub updated_at: NaiveDateTime,
    pub user_id: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    UidBlank,
    UidTaken,
    ProviderBlank,
}

pub const MODEL_NAME: &str = "identity";

impl crate::app::lib::validation_error_formatter::ToEntry for Error {
    fn entry(self) -> crate::app::lib::validation_error_formatter::Entry {
        match self {
            Self::UidBlank => {
                crate::app::lib::validation_error_formatter::Entry::new(MODEL_NAME, "uid", "blank")
            }
            Self::UidTaken => {
                crate::app::lib::validation_error_formatter::Entry::new(MODEL_NAME, "uid", "taken")
            }
            Self::ProviderBlank => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "provider", "blank",
            ),
        }
    }
}

pub fn validate(uid: Option<&str>, provider: Option<&str>, uid_taken: bool) -> Vec<Error> {
    let mut errors = Vec::new();
    if crate::vendor::ruby_string::is_nil_or_blank(uid) {
        errors.push(Error::UidBlank);
    }
    if uid_taken {
        errors.push(Error::UidTaken);
    }
    if crate::vendor::ruby_string::is_nil_or_blank(provider) {
        errors.push(Error::ProviderBlank);
    }
    errors
}

impl Identity {
    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM identities WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn find_for_omniauth(pool: &PgPool, uid: &str, provider: &str) -> AppResult<Self> {
        if let Some(existing) = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM identities WHERE uid = $1 AND provider = $2"
        )))
        .bind(uid)
        .bind(provider)
        .fetch_optional(pool)
        .await?
        {
            return Ok(existing);
        }

        if let Some(error) = validate(Some(uid), Some(provider), false).first() {
            return Err(crate::app::lib::validation_error_formatter::validation(&[
                error.entry(),
            ]));
        }

        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO identities (uid, provider, created_at, updated_at) \
             VALUES ($1,$2,(now() AT TIME ZONE 'UTC'),(now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
        )))
        .bind(uid)
        .bind(provider)
        .fetch_one(pool)
        .await?)
    }
}
