use crate::vendor::ruby_string::is_blank;
use chrono::NaiveDateTime;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};

pub const COLUMNS: &str = "id, account_id, by_moderator, created_at, updated_at, uri";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Tombstone {
    pub id: i64,
    pub account_id: i64,
    pub by_moderator: Option<bool>,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
    pub uri: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TombstoneChanges {
    pub account_id: Option<i64>,
    pub by_moderator: Option<Option<bool>>,
    pub uri: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValidationError {
    AccountMissing,
    UriBlank,
}

pub const MODEL_NAME: &str = "tombstone";

impl crate::app::lib::validation_error_formatter::ToEntry for ValidationError {
    fn entry(self) -> crate::app::lib::validation_error_formatter::Entry {
        match self {
            Self::AccountMissing => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "account", "required",
            ),
            Self::UriBlank => {
                crate::app::lib::validation_error_formatter::Entry::new(MODEL_NAME, "uri", "blank")
            }
        }
    }
}

pub fn validation_errors(account_exists: bool, uri: Option<&str>) -> Vec<ValidationError> {
    let mut errors = Vec::new();
    if !account_exists {
        errors.push(ValidationError::AccountMissing);
    }
    if uri.is_none_or(is_blank) {
        errors.push(ValidationError::UriBlank);
    }
    errors
}

async fn validate(pool: &PgPool, account_id: i64, uri: &str) -> AppResult<()> {
    let account_exists = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM accounts WHERE id=$1)")
        .bind(account_id)
        .fetch_one(pool)
        .await?;
    let errors = validation_errors(account_exists, Some(uri));
    match crate::app::lib::validation_error_formatter::validation_if_any(&errors) {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

impl Tombstone {
    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM tombstones WHERE id=$1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn find_by_uri(pool: &PgPool, uri: &str) -> AppResult<Option<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM tombstones WHERE uri=$1 LIMIT 1"
        )))
        .bind(uri)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn exists_by_uri(pool: &PgPool, uri: &str) -> AppResult<bool> {
        Ok(
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM tombstones WHERE uri=$1)")
                .bind(uri)
                .fetch_one(pool)
                .await?,
        )
    }

    pub async fn create(
        pool: &PgPool,
        account_id: i64,
        uri: &str,
        by_moderator: Option<bool>,
    ) -> AppResult<Self> {
        validate(pool, account_id, uri).await?;
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO tombstones \
             (account_id,by_moderator,uri,created_at,updated_at) \
             VALUES ($1,$2,$3,(now() AT TIME ZONE 'UTC'),(now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
        )))
        .bind(account_id)
        .bind(by_moderator)
        .bind(uri)
        .fetch_one(pool)
        .await?)
    }

    pub async fn find_or_create(
        pool: &PgPool,
        account_id: i64,
        uri: &str,
        by_moderator: Option<bool>,
    ) -> AppResult<Self> {
        if let Some(existing) = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM tombstones WHERE account_id=$1 AND uri=$2 LIMIT 1"
        )))
        .bind(account_id)
        .bind(uri)
        .fetch_optional(pool)
        .await?
        {
            Ok(existing)
        } else {
            Self::create(pool, account_id, uri, by_moderator).await
        }
    }

    pub async fn update(&self, pool: &PgPool, changes: TombstoneChanges) -> AppResult<Self> {
        let account_id = changes.account_id.unwrap_or(self.account_id);
        let by_moderator = changes.by_moderator.unwrap_or(self.by_moderator);
        let uri = changes.uri.unwrap_or_else(|| self.uri.clone());
        validate(pool, account_id, &uri).await?;
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE tombstones SET account_id=$2,by_moderator=$3,uri=$4,\
             updated_at=(now() AT TIME ZONE 'UTC') WHERE id=$1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(account_id)
        .bind(by_moderator)
        .bind(uri)
        .fetch_one(pool)
        .await?)
    }

    pub async fn destroy(self, pool: &PgPool) -> AppResult<()> {
        sqlx::query("DELETE FROM tombstones WHERE id=$1")
            .bind(self.id)
            .execute(pool)
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validation_matches_required_account_and_uri_presence() {
        assert!(validation_errors(true, Some("https://example.com/objects/1")).is_empty());
        assert_eq!(
            validation_errors(false, Some(" \n")),
            [ValidationError::AccountMissing, ValidationError::UriBlank]
        );
    }
}
