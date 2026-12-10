use crate::vendor::ruby_string::is_blank;
use chrono::NaiveDateTime;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct AccountDomainBlock {
    pub id: i64,
    pub account_id: i64,
    pub domain: String,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

pub const COLUMNS: &str = "id, account_id, domain, created_at, updated_at";

pub fn exclude_domain_cache_key(account_id: i64, domain: &str) -> String {
    format!("exclude_domains/{account_id}/{domain}")
}

pub fn exclude_domains_cache_key(account_id: i64) -> String {
    format!("exclude_domains_for:{account_id}")
}

pub const MODEL_NAME: &str = "account_domain_block";

fn domain_error(kind: &str) -> AppError {
    crate::app::lib::validation_error_formatter::validation(&[
        crate::app::lib::validation_error_formatter::Entry::new(MODEL_NAME, "domain", kind),
    ])
}

impl AccountDomainBlock {
    pub async fn find_by_pair(
        pool: &PgPool,
        account_id: i64,
        domain: &str,
    ) -> AppResult<Option<AccountDomainBlock>> {
        Ok(
            sqlx::query_as::<_, AccountDomainBlock>(sqlx::AssertSqlSafe(format!(
                "SELECT {COLUMNS} FROM account_domain_blocks WHERE account_id = $1 AND domain = $2"
            )))
            .bind(account_id)
            .bind(domain)
            .fetch_optional(pool)
            .await?,
        )
    }

    pub async fn block_domain(
        pool: &PgPool,
        redis: &mut ConnectionManager,
        account_id: i64,
        domain: &str,
    ) -> AppResult<AccountDomainBlock> {
        let normalized = match crate::vendor::addressable_host::normalize_domain(Some(domain)) {
            Ok(Some(normalized)) => normalized,
            Ok(None) => String::new(),
            Err(_) => return Err(domain_error("invalid")),
        };

        if is_blank(&normalized) {
            return Err(domain_error("blank"));
        }
        if !crate::validators::domain_validator::is_compliant(&normalized) {
            return Err(domain_error("invalid"));
        }

        if let Some(existing) =
            AccountDomainBlock::find_by_pair(pool, account_id, &normalized).await?
        {
            return Ok(existing);
        }

        let record = sqlx::query_as::<_, AccountDomainBlock>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO account_domain_blocks (account_id, domain, created_at, updated_at) \
             VALUES ($1, $2, (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
        )))
        .bind(account_id)
        .bind(&normalized)
        .fetch_one(pool)
        .await
        .map_err(|error| match &error {
            error if crate::error::is_unique_violation(error) => domain_error("taken"),
            _ => AppError::Db(error),
        })?;

        record.run_commit_callbacks(redis).await?;
        Ok(record)
    }

    pub async fn destroy(&self, pool: &PgPool, redis: &mut ConnectionManager) -> AppResult<()> {
        sqlx::query("DELETE FROM account_domain_blocks WHERE id = $1")
            .bind(self.id)
            .execute(pool)
            .await?;
        self.run_commit_callbacks(redis).await
    }

    pub async fn run_commit_callbacks(&self, redis: &mut ConnectionManager) -> AppResult<()> {
        crate::config::cache::delete(redis, &exclude_domains_cache_key(self.account_id)).await?;
        crate::config::cache::delete(
            redis,
            &exclude_domain_cache_key(self.account_id, &self.domain),
        )
        .await?;
        crate::models::concerns::relationship_cacheable::invalidate_follow_recommendations_cache(
            redis,
            self.account_id,
        )
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_two_cache_keys_have_different_shapes() {
        assert_eq!(exclude_domains_cache_key(7), "exclude_domains_for:7");
        assert_eq!(
            exclude_domain_cache_key(7, "example.com"),
            "exclude_domains/7/example.com"
        );
    }
}
