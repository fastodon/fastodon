use crate::vendor::ruby_string::is_blank;
use chrono::NaiveDateTime;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};
use crate::vendor::addressable_host;

pub const COLUMNS: &str = "id, created_at, domain, updated_at";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct UnavailableDomain {
    pub id: i64,
    pub created_at: NaiveDateTime,
    pub domain: String,
    pub updated_at: NaiveDateTime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValidationError {
    DomainBlank,
    DomainInvalid,
    DomainTaken,
}

pub const MODEL_NAME: &str = "unavailable_domain";

impl crate::app::lib::validation_error_formatter::ToEntry for ValidationError {
    fn entry(self) -> crate::app::lib::validation_error_formatter::Entry {
        match self {
            Self::DomainBlank => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "domain", "blank",
            ),
            Self::DomainInvalid => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "domain", "invalid",
            ),
            Self::DomainTaken => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "domain", "taken",
            ),
        }
    }
}

pub fn normalize(domain: Option<&str>) -> Result<String, ValidationError> {
    let normalized = addressable_host::normalize_domain(domain)
        .map_err(|_| ValidationError::DomainInvalid)?
        .unwrap_or_default();
    if is_blank(&normalized) {
        Err(ValidationError::DomainBlank)
    } else {
        Ok(normalized)
    }
}

pub fn domain_variants(domain: &str) -> Vec<String> {
    let segments: Vec<&str> = domain.split('.').collect();
    (0..segments.len())
        .map(|index| segments[index..].join("."))
        .collect()
}

async fn reset_cache(redis: &mut ConnectionManager) -> AppResult<()> {
    crate::config::cache::delete(redis, "unavailable_domains").await
}

impl UnavailableDomain {
    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM unavailable_domains WHERE id=$1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn find_by_domain(pool: &PgPool, domain: &str) -> AppResult<Option<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM unavailable_domains WHERE domain=$1 LIMIT 1"
        )))
        .bind(domain)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn create(
        pool: &PgPool,
        redis: &mut ConnectionManager,
        domain: &str,
    ) -> AppResult<Result<Self, ValidationError>> {
        let domain = match normalize(Some(domain)) {
            Ok(domain) => domain,
            Err(error) => return Ok(Err(error)),
        };
        let row = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO unavailable_domains (domain,created_at,updated_at) \
             VALUES ($1,(now() AT TIME ZONE 'UTC'),(now() AT TIME ZONE 'UTC')) \
             ON CONFLICT (domain) DO NOTHING RETURNING {COLUMNS}"
        )))
        .bind(domain)
        .fetch_optional(pool)
        .await?;
        let Some(row) = row else {
            return Ok(Err(ValidationError::DomainTaken));
        };
        reset_cache(redis).await?;
        Ok(Ok(row))
    }

    pub async fn update(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        domain: &str,
    ) -> AppResult<Result<Self, ValidationError>> {
        let domain = match normalize(Some(domain)) {
            Ok(domain) => domain,
            Err(error) => return Ok(Err(error)),
        };
        let row = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE unavailable_domains SET domain=$2,updated_at=(now() AT TIME ZONE 'UTC') \
             WHERE id=$1 AND NOT EXISTS(SELECT 1 FROM unavailable_domains WHERE domain=$2 AND id<>$1) \
             RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(domain)
        .fetch_optional(pool)
        .await?;
        let Some(row) = row else {
            return Ok(Err(ValidationError::DomainTaken));
        };
        reset_cache(redis).await?;
        Ok(Ok(row))
    }

    pub async fn destroy(self, pool: &PgPool, redis: &mut ConnectionManager) -> AppResult<()> {
        sqlx::query("DELETE FROM unavailable_domains WHERE id=$1")
            .bind(self.id)
            .execute(pool)
            .await?;
        reset_cache(redis).await
    }

    pub fn to_log_human_identifier(&self) -> &str {
        &self.domain
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalization_variants_and_identifier_match_the_model() {
        assert_eq!(
            normalize(Some(" BÜCHER.Example/ ")).unwrap(),
            "xn--bcher-kva.example"
        );
        assert_eq!(normalize(Some(" \0")), Err(ValidationError::DomainBlank));
        assert_eq!(
            domain_variants("one.two.example"),
            ["one.two.example", "two.example", "example"]
        );
        let row = UnavailableDomain {
            id: 1,
            created_at: NaiveDateTime::default(),
            domain: "example.com".to_owned(),
            updated_at: NaiveDateTime::default(),
        };
        assert_eq!(row.to_log_human_identifier(), "example.com");
    }
}
