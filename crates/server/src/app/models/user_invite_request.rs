use crate::vendor::ruby_string::is_blank;
use chrono::NaiveDateTime;
use sqlx::PgPool;

use crate::app::lib::validation_error_formatter::ToEntry;
use crate::error::{AppError, AppResult};

pub const MODEL_NAME: &str = "user_invite_request";
pub const TEXT_SIZE_LIMIT: usize = 420;
pub const COLUMNS: &str = "id, created_at, text, updated_at, user_id";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct UserInviteRequest {
    pub id: i64,
    pub created_at: NaiveDateTime,
    pub text: Option<String>,
    pub updated_at: NaiveDateTime,
    pub user_id: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UserInviteRequestChanges {
    pub text: Option<Option<String>>,
    pub user_id: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValidationError {
    UserMissing,
    TextBlank,
    TextTooLong,
}

impl crate::app::lib::validation_error_formatter::ToEntry for ValidationError {
    fn entry(self) -> crate::app::lib::validation_error_formatter::Entry {
        match self {
            Self::UserMissing => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "user", "required",
            ),
            Self::TextBlank => {
                crate::app::lib::validation_error_formatter::Entry::new(MODEL_NAME, "text", "blank")
            }
            Self::TextTooLong => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "text", "too_long",
            )
            .counting(TEXT_SIZE_LIMIT as i64),
        }
    }
}

pub fn validation_errors(user_exists: bool, text: Option<&str>) -> Vec<ValidationError> {
    let mut errors = Vec::new();
    if !user_exists {
        errors.push(ValidationError::UserMissing);
    }
    if text.is_none_or(is_blank) {
        errors.push(ValidationError::TextBlank);
    }
    if text.is_some_and(|text| text.chars().count() > TEXT_SIZE_LIMIT) {
        errors.push(ValidationError::TextTooLong);
    }
    errors
}

async fn validate(pool: &PgPool, user_id: i64, text: Option<&str>) -> AppResult<()> {
    let user_exists = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM users WHERE id=$1)")
        .bind(user_id)
        .fetch_one(pool)
        .await?;
    let errors = validation_errors(user_exists, text);
    if errors.is_empty() {
        Ok(())
    } else {
        Err(AppError::Validation(
            errors
                .iter()
                .copied()
                .map(ValidationError::message)
                .collect::<Vec<_>>()
                .join(", "),
        ))
    }
}

impl UserInviteRequest {
    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM user_invite_requests WHERE id=$1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn find_by_user(pool: &PgPool, user_id: i64) -> AppResult<Option<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM user_invite_requests WHERE user_id=$1 LIMIT 1"
        )))
        .bind(user_id)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn create(pool: &PgPool, user_id: i64, text: Option<&str>) -> AppResult<Self> {
        validate(pool, user_id, text).await?;
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO user_invite_requests (text,user_id,created_at,updated_at) \
             VALUES ($1,$2,(now() AT TIME ZONE 'UTC'),(now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
        )))
        .bind(text)
        .bind(user_id)
        .fetch_one(pool)
        .await?)
    }

    pub async fn update(
        &self,
        pool: &PgPool,
        changes: UserInviteRequestChanges,
    ) -> AppResult<Self> {
        let text = changes.text.unwrap_or_else(|| self.text.clone());
        let user_id = changes.user_id.unwrap_or(self.user_id);
        validate(pool, user_id, text.as_deref()).await?;
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE user_invite_requests SET text=$2,user_id=$3,\
             updated_at=(now() AT TIME ZONE 'UTC') WHERE id=$1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(text)
        .bind(user_id)
        .fetch_one(pool)
        .await?)
    }

    pub async fn destroy(self, pool: &PgPool) -> AppResult<()> {
        sqlx::query("DELETE FROM user_invite_requests WHERE id=$1")
            .bind(self.id)
            .execute(pool)
            .await?;
        Ok(())
    }
}
