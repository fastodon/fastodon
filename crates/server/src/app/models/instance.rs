use std::collections::HashSet;

use chrono::{Duration, NaiveDate};
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};

pub const COLUMNS: &str = "domain, accounts_count";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Instance {
    pub domain: String,
    pub accounts_count: Option<i64>,
    pub failure_days: Option<u32>,
}

#[derive(Debug, Clone, sqlx::FromRow)]
struct InstanceRow {
    domain: String,
    accounts_count: Option<i64>,
}

impl From<InstanceRow> for Instance {
    fn from(row: InstanceRow) -> Self {
        Self {
            domain: row.domain,
            accounts_count: row.accounts_count,
            failure_days: None,
        }
    }
}

async fn rows(pool: &PgPool, sql: &str, binds: &[String]) -> AppResult<Vec<Instance>> {
    let mut query = sqlx::query_as::<_, InstanceRow>(sqlx::AssertSqlSafe(sql));
    for bind in binds {
        query = query.bind(bind);
    }
    Ok(query
        .fetch_all(pool)
        .await?
        .into_iter()
        .map(Into::into)
        .collect())
}

impl Instance {
    pub async fn find(pool: &PgPool, domain: &str) -> AppResult<Self> {
        sqlx::query_as::<_, InstanceRow>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM instances WHERE domain=$1"
        )))
        .bind(domain)
        .fetch_optional(pool)
        .await?
        .map(Into::into)
        .ok_or(AppError::NotFound)
    }

    /// `Instance.find_or_initialize_by(domain:)`: a domain the view has not picked up yet, such
    /// as one blocked a moment ago, still has its page, with no accounts counted.
    pub async fn find_or_initialize_by(pool: &PgPool, domain: &str) -> AppResult<Self> {
        match Self::find(pool, domain).await {
            Err(AppError::NotFound) => Ok(Self {
                domain: domain.to_owned(),
                accounts_count: None,
                failure_days: None,
            }),
            other => other,
        }
    }

    pub async fn searchable(pool: &PgPool) -> AppResult<Vec<Self>> {
        rows(
            pool,
            &format!(
                "SELECT {COLUMNS} FROM instances WHERE domain NOT IN (SELECT domain FROM domain_blocks)"
            ),
            &[],
        )
        .await
    }

    pub async fn matches_domain(pool: &PgPool, value: &str) -> AppResult<Vec<Self>> {
        rows(
            pool,
            &format!("SELECT {COLUMNS} FROM instances WHERE domain ILIKE $1"),
            &[format!("%{value}%")],
        )
        .await
    }

    pub async fn domain_starts_with(pool: &PgPool, value: &str) -> AppResult<Vec<Self>> {
        let escaped = crate::models::application_record::sanitize_sql_like(value);
        rows(
            pool,
            &format!("SELECT {COLUMNS} FROM instances WHERE domain ILIKE $1 ESCAPE E'\\\\'"),
            &[format!("{escaped}%")],
        )
        .await
    }

    pub async fn searchable_domains_starting_with(
        pool: &PgPool,
        value: &str,
        limit: i64,
    ) -> AppResult<Vec<String>> {
        let escaped = crate::models::application_record::sanitize_sql_like(value);
        Ok(sqlx::query_scalar(
            "SELECT domain FROM instances WHERE domain NOT IN (SELECT domain FROM domain_blocks) \
             AND domain ILIKE $1 ESCAPE E'\\\\' LIMIT $2",
        )
        .bind(format!("{escaped}%"))
        .bind(limit)
        .fetch_all(pool)
        .await?)
    }

    pub async fn by_domain_and_subdomains(pool: &PgPool, domain: &str) -> AppResult<Vec<Self>> {
        rows(
            pool,
            &format!(
                "SELECT {COLUMNS} FROM instances WHERE reverse('.' || domain) LIKE reverse($1)"
            ),
            &[format!("%.{domain}")],
        )
        .await
    }

    pub async fn with_domain_follows(pool: &PgPool, domains: &[String]) -> AppResult<Vec<Self>> {
        Ok(
            sqlx::query_as::<_, InstanceRow>(sqlx::AssertSqlSafe(format!(
                "SELECT {COLUMNS} FROM instances WHERE domain=ANY($1) AND EXISTS (\
             SELECT 1 FROM follows JOIN accounts ON follows.account_id=accounts.id \
             OR follows.target_account_id=accounts.id WHERE accounts.domain=instances.domain)"
            )))
            .bind(domains)
            .fetch_all(pool)
            .await?
            .into_iter()
            .map(Into::into)
            .collect(),
        )
    }

    pub async fn domain_block(
        &self,
        pool: &PgPool,
    ) -> AppResult<Option<super::domain_block::DomainBlock>> {
        let row: Option<(String, i32, bool, bool, bool)> = sqlx::query_as(
            "SELECT domain,severity,reject_media,reject_reports,obfuscate \
             FROM domain_blocks WHERE domain=$1",
        )
        .bind(&self.domain)
        .fetch_optional(pool)
        .await?;
        Ok(row.and_then(
            |(domain, severity, reject_media, reject_reports, obfuscate)| {
                super::domain_block::Severity::from_i32(severity).map(|severity| {
                    let mut block = super::domain_block::DomainBlock::new(domain, severity);
                    block.reject_media = reject_media;
                    block.reject_reports = reject_reports;
                    block.obfuscate = obfuscate;
                    block
                })
            },
        ))
    }

    pub async fn domain_allow(
        &self,
        pool: &PgPool,
    ) -> AppResult<Option<super::domain_allow::DomainAllow>> {
        Ok(
            sqlx::query_as("SELECT id,domain,created_at FROM domain_allows WHERE domain=$1")
                .bind(&self.domain)
                .fetch_optional(pool)
                .await?,
        )
    }

    pub async fn unavailable_domain(
        &self,
        pool: &PgPool,
    ) -> AppResult<Option<super::unavailable_domain::UnavailableDomain>> {
        super::unavailable_domain::UnavailableDomain::find_by_domain(pool, &self.domain).await
    }

    pub async fn accounts(&self, pool: &PgPool) -> AppResult<Vec<super::account::AccountRow>> {
        Ok(
            sqlx::query_as::<_, super::account::AccountRow>(sqlx::AssertSqlSafe(format!(
                "SELECT {} FROM accounts WHERE domain=$1",
                super::account::COLUMNS
            )))
            .bind(&self.domain)
            .fetch_all(pool)
            .await?,
        )
    }

    pub async fn moderation_notes(
        &self,
        pool: &PgPool,
    ) -> AppResult<Vec<super::instance_moderation_note::InstanceModerationNote>> {
        super::instance_moderation_note::InstanceModerationNote::chronological(pool, &self.domain)
            .await
    }

    pub async fn is_purgeable(&self, pool: &PgPool) -> AppResult<bool> {
        Ok(self.unavailable_domain(pool).await?.is_some()
            || self
                .domain_block(pool)
                .await?
                .is_some_and(|block| block.is_suspend()))
    }

    pub async fn is_unavailable(&self, pool: &PgPool) -> AppResult<bool> {
        Ok(self.unavailable_domain(pool).await?.is_some())
    }

    pub async fn is_failing(&self, pool: &PgPool) -> AppResult<bool> {
        Ok(self.failure_days.is_some() || self.is_unavailable(pool).await?)
    }

    pub fn to_param(&self) -> &str {
        &self.domain
    }

    pub fn to_log_human_identifier(&self) -> &str {
        self.to_param()
    }

    pub async fn exhausted_deliveries_days(
        &self,
        redis: &mut ConnectionManager,
    ) -> Result<Vec<NaiveDate>, crate::app::lib::delivery_failure_tracker::Error> {
        crate::app::lib::delivery_failure_tracker::exhausted_deliveries_days(redis, &self.domain)
            .await
    }

    pub async fn availability_over_days(
        &self,
        redis: &mut ConnectionManager,
        num_days: i64,
        end_date: NaiveDate,
    ) -> Result<Vec<(NaiveDate, bool)>, crate::app::lib::delivery_failure_tracker::Error> {
        let exhausted = self.exhausted_deliveries_days(redis).await?;
        let failures: HashSet<NaiveDate> = exhausted.iter().copied().collect();
        let period_end = exhausted.last().copied().unwrap_or(end_date);
        let period_start = period_end - Duration::days(num_days);
        Ok((0..=num_days)
            .map(|offset| {
                let date = period_start + Duration::days(offset);
                (date, failures.contains(&date))
            })
            .collect())
    }

    pub fn readonly(&self) -> bool {
        super::concerns::database_view_record::readonly()
    }

    pub async fn refresh(pool: &PgPool) -> AppResult<()> {
        super::concerns::database_view_record::refresh(pool, "instances").await
    }
}
