use crate::vendor::ruby_string::is_blank;
use chrono::NaiveDateTime;
use sqlx::PgPool;

use crate::app::lib::validation_error_formatter::ToEntry;
use crate::error::{AppError, AppResult};

pub const CONTENT_SIZE_LIMIT: usize = 2_000;

pub const COLUMNS: &str = "id, account_id, content, created_at, domain, updated_at";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct InstanceModerationNote {
    pub id: i64,
    pub account_id: i64,
    pub content: Option<String>,
    pub created_at: NaiveDateTime,
    pub domain: String,
    pub updated_at: NaiveDateTime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    ContentBlank,
    ContentTooLong,
    DomainBlank,
    DomainInvalid,
}

pub const MODEL_NAME: &str = "instance_moderation_note";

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
            Self::DomainBlank => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "domain", "blank",
            ),
            Self::DomainInvalid => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "domain", "invalid",
            ),
        }
    }
}

pub fn validate(content: Option<&str>, domain: Option<&str>) -> Vec<Error> {
    let mut errors = Vec::new();
    if content.is_none_or(is_blank) {
        errors.push(Error::ContentBlank);
    }
    if content.is_some_and(|content| content.chars().count() > CONTENT_SIZE_LIMIT) {
        errors.push(Error::ContentTooLong);
    }
    if domain.is_none_or(is_blank) {
        errors.push(Error::DomainBlank);
    }
    if domain.is_some_and(|domain| !crate::validators::domain_validator::is_compliant(domain)) {
        errors.push(Error::DomainInvalid);
    }
    errors
}

pub fn normalize_domain(domain: &str) -> Option<String> {
    crate::vendor::addressable_host::normalize_domain(Some(domain))
        .ok()
        .flatten()
}

impl InstanceModerationNote {
    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM instance_moderation_notes WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn chronological(pool: &PgPool, domain: &str) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM instance_moderation_notes WHERE domain = $1 ORDER BY id ASC"
        )))
        .bind(domain)
        .fetch_all(pool)
        .await?)
    }

    pub async fn create(
        pool: &PgPool,
        redis: &mut redis::aio::ConnectionManager,
        account_id: i64,
        domain: &str,
        content: &str,
    ) -> AppResult<Self> {
        let Some(normalized) = normalize_domain(domain) else {
            return Err(crate::app::lib::validation_error_formatter::validation(&[
                Error::DomainInvalid.entry(),
            ]));
        };
        if let Some(error) = validate(Some(content), Some(&normalized)).first() {
            return Err(crate::app::lib::validation_error_formatter::validation(&[
                error.entry(),
            ]));
        }
        let row = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO instance_moderation_notes \
             (account_id, domain, content, created_at, updated_at) \
             VALUES ($1,$2,$3,(now() AT TIME ZONE 'UTC'),(now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
        )))
        .bind(account_id)
        .bind(&normalized)
        .bind(content)
        .fetch_one(pool)
        .await?;
        crate::models::concerns::domain_materializable::after_create_commit(
            pool,
            redis,
            Some(&normalized),
        )
        .await?;
        Ok(row)
    }

    pub async fn destroy(&self, pool: &PgPool) -> AppResult<()> {
        sqlx::query("DELETE FROM instance_moderation_notes WHERE id = $1")
            .bind(self.id)
            .execute(pool)
            .await?;
        Ok(())
    }
}
