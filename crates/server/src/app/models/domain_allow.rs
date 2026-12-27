use crate::vendor::ruby_string::is_blank;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::error::AppResult;
use crate::models::concerns::domain_materializable;
use crate::models::paginable;
use crate::validators::domain_validator;
use crate::vendor::addressable_host;

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct DomainAllow {
    pub id: i64,
    pub domain: String,
    pub created_at: chrono::NaiveDateTime,
}

const COLUMNS: &str = "id, domain, created_at";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    DomainBlank,
    DomainInvalid,
    DomainTaken,
    DomainUnparseable,
}

pub const MODEL_NAME: &str = "domain_allow";

impl Error {
    pub fn entry_for(self, model: &str) -> crate::app::lib::validation_error_formatter::Entry {
        let kind = match self {
            Self::DomainBlank => "blank",
            Self::DomainInvalid | Self::DomainUnparseable => "invalid",
            Self::DomainTaken => "taken",
        };
        crate::app::lib::validation_error_formatter::Entry::new(model, "domain", kind)
    }
}

impl crate::app::lib::validation_error_formatter::ToEntry for Error {
    fn entry(self) -> crate::app::lib::validation_error_formatter::Entry {
        self.entry_for(MODEL_NAME)
    }
}

impl DomainAllow {
    pub fn to_log_human_identifier(&self) -> &str {
        &self.domain
    }
}

pub fn lookup_key(domain: Option<&str>) -> Result<Option<String>, addressable_host::Error> {
    let Some(domain) = domain else {
        return Ok(None);
    };
    if is_blank(domain) {
        return Ok(None);
    }
    let stripped: String = crate::vendor::ruby_string::strip(domain)
        .chars()
        .filter(|&c| c != '/')
        .collect();
    Ok(Some(addressable_host::normalized_host(&stripped)?))
}

pub async fn rule_for_db(pool: &PgPool, domain: Option<&str>) -> AppResult<Option<DomainAllow>> {
    let Some(key) = lookup_key(domain)? else {
        return Ok(None);
    };
    Ok(
        sqlx::query_as::<_, DomainAllow>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM domain_allows WHERE domain = $1"
        )))
        .bind(key)
        .fetch_optional(pool)
        .await?,
    )
}

pub async fn allowed_db(pool: &PgPool, domain: Option<&str>) -> AppResult<bool> {
    Ok(rule_for_db(pool, domain).await?.is_some())
}

pub async fn allowed_domains_db(pool: &PgPool) -> AppResult<Vec<String>> {
    Ok(
        sqlx::query_scalar::<_, String>("SELECT domain FROM domain_allows ORDER BY id")
            .fetch_all(pool)
            .await?,
    )
}

/// `DomainAllow.where(domain: domains).pluck(:domain)`.
pub async fn existing_domains(pool: &PgPool, domains: &[String]) -> AppResult<Vec<String>> {
    if domains.is_empty() {
        return Ok(Vec::new());
    }
    Ok(
        sqlx::query_scalar::<_, String>("SELECT domain FROM domain_allows WHERE domain = ANY($1)")
            .bind(domains)
            .fetch_all(pool)
            .await?,
    )
}

pub fn normalize_and_validate(domain: Option<&str>) -> Result<String, Error> {
    let normalized = match addressable_host::normalize_domain(domain) {
        Ok(value) => value,
        Err(_) => return Err(Error::DomainUnparseable),
    };
    let Some(normalized) = normalized else {
        return Err(Error::DomainBlank);
    };
    if is_blank(&normalized) {
        return Err(Error::DomainBlank);
    }
    if !domain_validator::is_compliant(&normalized) {
        return Err(Error::DomainInvalid);
    }
    Ok(normalized)
}

pub async fn create(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    domain: &str,
) -> AppResult<Result<DomainAllow, Error>> {
    create_attributed(pool, redis, domain, None).await
}

/// `DomainAllow.create(domain:, moderation_subscription_id:)`.
pub async fn create_attributed(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    domain: &str,
    moderation_subscription_id: Option<i64>,
) -> AppResult<Result<DomainAllow, Error>> {
    let normalized = match normalize_and_validate(Some(domain)) {
        Ok(value) => value,
        Err(error) => return Ok(Err(error)),
    };
    let inserted = sqlx::query_as::<_, DomainAllow>(sqlx::AssertSqlSafe(format!(
        "INSERT INTO domain_allows (domain, moderation_subscription_id, created_at, updated_at) \
         VALUES ($1, $2, now(), now()) ON CONFLICT (domain) DO NOTHING RETURNING {COLUMNS}"
    )))
    .bind(&normalized)
    .bind(moderation_subscription_id)
    .fetch_optional(pool)
    .await?;
    let Some(row) = inserted else {
        return Ok(Err(Error::DomainTaken));
    };
    domain_materializable::after_create_commit(pool, redis, Some(&row.domain)).await?;
    Ok(Ok(row))
}

pub async fn paginated_by_id(
    pool: &PgPool,
    limit: i64,
    cursor: paginable::Cursor,
) -> AppResult<Vec<DomainAllow>> {
    let page = paginable::to_a_paginated_by_id(limit, cursor, 1);
    let sql = format!("SELECT {COLUMNS} FROM domain_allows WHERE TRUE{}", page.sql);
    let rows = page
        .fetch_all(
            sqlx::query_as::<_, DomainAllow>(sqlx::AssertSqlSafe(&*sql)),
            pool,
        )
        .await?;
    Ok(rows)
}

pub async fn find(pool: &PgPool, id: i64) -> AppResult<DomainAllow> {
    crate::models::application_record::find(pool, "domain_allows", COLUMNS, id).await
}

pub async fn find_by_domain(pool: &PgPool, domain: &str) -> AppResult<Option<DomainAllow>> {
    Ok(
        sqlx::query_as::<_, DomainAllow>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM domain_allows WHERE domain = $1"
        )))
        .bind(domain)
        .fetch_optional(pool)
        .await?,
    )
}

pub async fn destroy(pool: &PgPool, id: i64) -> AppResult<bool> {
    let affected = sqlx::query("DELETE FROM domain_allows WHERE id = $1")
        .bind(id)
        .execute(pool)
        .await?
        .rows_affected();
    Ok(affected > 0)
}

/// `log_action(action, target)`: the target's class, id and `to_log_human_identifier`.
impl From<&DomainAllow> for crate::models::admin_action_log::LogTarget {
    fn from(record: &DomainAllow) -> Self {
        Self::new("DomainAllow", record.id, record.to_log_human_identifier())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blank_domains_have_no_rule() {
        assert_eq!(lookup_key(None), Ok(None));
        assert_eq!(lookup_key(Some("")), Ok(None));
        assert_eq!(lookup_key(Some("  \u{a0}")), Ok(None));
    }

    #[test]
    fn every_slash_is_deleted_before_the_lookup() {
        assert_eq!(
            lookup_key(Some(" ex/ample.com/ ")).unwrap().as_deref(),
            Some("example.com")
        );
    }

    #[test]
    fn the_lookup_normalizes_case_and_idna() {
        assert_eq!(
            lookup_key(Some("EXAMPLE.COM")).unwrap().as_deref(),
            Some("example.com")
        );
        assert_eq!(
            lookup_key(Some("bücher.example")).unwrap().as_deref(),
            Some("xn--bcher-kva.example")
        );
    }

    #[test]
    fn an_unparseable_host_is_an_error_not_a_miss() {
        assert!(lookup_key(Some("exa mple.com")).is_err());
    }

    #[test]
    fn validation_reports_each_rule() {
        assert_eq!(normalize_and_validate(None), Err(Error::DomainBlank));
        assert_eq!(normalize_and_validate(Some("   ")), Err(Error::DomainBlank));
        assert_eq!(
            normalize_and_validate(Some("example.com")).as_deref(),
            Ok("example.com")
        );
    }
}
