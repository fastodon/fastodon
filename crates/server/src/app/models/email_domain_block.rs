use crate::models::domain_block::domain_variants;
use crate::vendor::addressable_host;
use crate::vendor::ruby_string::is_blank;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmailDomainBlock {
    pub domain: String,
    pub allow_with_approval: bool,
}

pub const MODEL_NAME: &str = "email_domain_block";

fn domain_error(kind: &str) -> AppError {
    crate::app::lib::validation_error_formatter::record_invalid_error(MODEL_NAME, "domain", kind)
}

impl EmailDomainBlock {
    pub fn new(domain: impl Into<String>, allow_with_approval: bool) -> Self {
        Self {
            domain: domain.into(),
            allow_with_approval,
        }
    }
}

pub trait Blocks {
    fn exists(&self, domain: &str, allow_with_approval: bool) -> bool;
}

impl Blocks for [EmailDomainBlock] {
    fn exists(&self, domain: &str, allow_with_approval: bool) -> bool {
        self.iter()
            .any(|block| block.domain == domain && block.allow_with_approval == allow_with_approval)
    }
}

impl Blocks for Vec<EmailDomainBlock> {
    fn exists(&self, domain: &str, allow_with_approval: bool) -> bool {
        self.as_slice().exists(domain, allow_with_approval)
    }
}

pub struct Matcher {
    hosts: Vec<Option<String>>,
}

impl Matcher {
    pub fn new<S: AsRef<str>>(inputs: &[S]) -> Self {
        let hosts = inputs
            .iter()
            .map(|input| {
                let input = input.as_ref();

                let domain = match input.split_once('@') {
                    Some((_, after)) => after,
                    None => input,
                };

                if is_blank(domain) {
                    return None;
                }

                let stripped = crate::vendor::ruby_string::strip(domain);

                addressable_host::normalized_host(stripped).ok()
            })
            .collect();

        Self { hosts }
    }

    pub fn has_invalid_uri(&self) -> bool {
        self.hosts.iter().any(Option::is_none)
    }

    pub fn variants(&self) -> Vec<String> {
        let mut variants: Vec<String> = Vec::new();

        for host in self.hosts.iter().flatten() {
            for variant in domain_variants(host) {
                if !variants.contains(&variant) {
                    variants.push(variant);
                }
            }
        }

        variants
    }

    pub fn is_blocking<S: Blocks + ?Sized>(&self, store: &S, allow_with_approval: bool) -> bool {
        self.variants()
            .iter()
            .any(|variant| store.exists(variant, allow_with_approval))
    }

    pub fn matches<S: Blocks + ?Sized>(&self, store: &S, allow_with_approval: bool) -> bool {
        self.is_blocking(store, allow_with_approval) || self.has_invalid_uri()
    }
}

pub fn is_blocked<S: Blocks + ?Sized, T: AsRef<str>>(store: &S, inputs: &[T]) -> bool {
    Matcher::new(inputs).matches(store, false)
}

pub fn requires_approval<S: Blocks + ?Sized, T: AsRef<str>>(store: &S, inputs: &[T]) -> bool {
    Matcher::new(inputs).matches(store, true)
}

use chrono::{DateTime, NaiveDateTime, Utc};
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};
use crate::models::trends_history::History;
use crate::validators::domain_validator;

pub struct HistoryTick<'a> {
    pub redis: &'a mut ConnectionManager,
    pub attempt_ip: &'a str,
    pub now: DateTime<Utc>,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct EmailDomainBlockRow {
    pub id: i64,
    pub domain: String,
    pub allow_with_approval: bool,
    pub parent_id: Option<i64>,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

const COLUMNS: &str = "id, domain, allow_with_approval, parent_id, created_at, updated_at";

impl EmailDomainBlockRow {
    pub fn normalize(domain: &str) -> AppResult<String> {
        let normalized = addressable_host::normalize_domain(Some(domain))
            .map_err(|_| domain_error("invalid"))?
            .unwrap_or_default();
        if normalized.is_empty() {
            return Err(domain_error("blank"));
        }
        if !domain_validator::is_compliant(&normalized) {
            return Err(domain_error("invalid"));
        }
        Ok(normalized)
    }

    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        crate::models::application_record::find(pool, "email_domain_blocks", COLUMNS, id).await
    }

    pub async fn destroy(&self, pool: &PgPool) -> AppResult<()> {
        self.destroy_tree(pool).await?;
        Ok(())
    }

    pub async fn destroy_tree(&self, pool: &PgPool) -> AppResult<u64> {
        sqlx::query(
            "WITH RECURSIVE descendants AS (SELECT id FROM email_domain_blocks WHERE id=$1 UNION SELECT child.id FROM email_domain_blocks child JOIN descendants parent ON child.parent_id=parent.id) DELETE FROM email_domain_blocks WHERE id IN (SELECT id FROM descendants)",
        )
        .bind(self.id)
        .execute(pool)
        .await
        .map(|result| result.rows_affected())
        .map_err(AppError::from)
    }

    pub async fn block<T: AsRef<str>>(pool: &PgPool, inputs: &[T]) -> AppResult<bool> {
        Self::matches(pool, inputs, false, None).await
    }

    pub async fn block_with_history<T: AsRef<str>>(
        pool: &PgPool,
        inputs: &[T],
        tick: HistoryTick<'_>,
    ) -> AppResult<bool> {
        Self::matches(pool, inputs, false, Some(tick)).await
    }

    pub async fn requires_approval<T: AsRef<str>>(pool: &PgPool, inputs: &[T]) -> AppResult<bool> {
        Self::matches(pool, inputs, true, None).await
    }

    pub async fn requires_approval_with_history<T: AsRef<str>>(
        pool: &PgPool,
        inputs: &[T],
        tick: HistoryTick<'_>,
    ) -> AppResult<bool> {
        Self::matches(pool, inputs, true, Some(tick)).await
    }

    async fn matches<T: AsRef<str>>(
        pool: &PgPool,
        inputs: &[T],
        allow_with_approval: bool,
        tick: Option<HistoryTick<'_>>,
    ) -> AppResult<bool> {
        let matcher = Matcher::new(inputs);
        let variants = matcher.variants();
        let blocking = if variants.is_empty() {
            false
        } else if let Some(tick) = tick {
            let ids: Vec<i64> = sqlx::query_scalar(
                "SELECT id FROM email_domain_blocks \
                 WHERE domain = ANY($1) AND allow_with_approval = $2",
            )
            .bind(&variants)
            .bind(allow_with_approval)
            .fetch_all(pool)
            .await?;
            for id in &ids {
                History::new("email_domain_blocks", *id)
                    .get(tick.now)
                    .add(tick.redis, tick.attempt_ip)
                    .await?;
            }
            !ids.is_empty()
        } else {
            sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS(SELECT 1 FROM email_domain_blocks \
                 WHERE domain = ANY($1) AND allow_with_approval = $2)",
            )
            .bind(&variants)
            .bind(allow_with_approval)
            .fetch_one(pool)
            .await?
        };
        Ok(blocking || matcher.has_invalid_uri())
    }

    pub async fn parents(pool: &PgPool) -> AppResult<Vec<EmailDomainBlockRow>> {
        let rows = sqlx::query_as::<_, EmailDomainBlockRow>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM email_domain_blocks WHERE parent_id IS NULL ORDER BY id"
        )))
        .fetch_all(pool)
        .await?;
        Ok(rows)
    }

    pub async fn parents_filtered(
        pool: &PgPool,
        allow_with_approval: Option<bool>,
    ) -> AppResult<Vec<EmailDomainBlockRow>> {
        Ok(
            sqlx::query_as::<_, EmailDomainBlockRow>(sqlx::AssertSqlSafe(format!(
                "SELECT {COLUMNS} FROM email_domain_blocks WHERE parent_id IS NULL \
             AND ($1::boolean IS NULL OR allow_with_approval=$1) ORDER BY id"
            )))
            .bind(allow_with_approval)
            .fetch_all(pool)
            .await?,
        )
    }

    pub async fn children(pool: &PgPool, parent_id: i64) -> AppResult<Vec<EmailDomainBlockRow>> {
        Ok(
            sqlx::query_as::<_, EmailDomainBlockRow>(sqlx::AssertSqlSafe(format!(
                "SELECT {COLUMNS} FROM email_domain_blocks WHERE parent_id = $1 ORDER BY id"
            )))
            .bind(parent_id)
            .fetch_all(pool)
            .await?,
        )
    }

    pub async fn exists_for_domain(pool: &PgPool, domain: &str) -> AppResult<bool> {
        Ok(sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM email_domain_blocks WHERE domain = $1)",
        )
        .bind(domain)
        .fetch_one(pool)
        .await?)
    }

    pub async fn find_by_domain(
        pool: &PgPool,
        domain: &str,
    ) -> AppResult<Option<EmailDomainBlockRow>> {
        let Ok(normalized) = Self::normalize(domain) else {
            return Ok(None);
        };
        Ok(
            sqlx::query_as::<_, EmailDomainBlockRow>(sqlx::AssertSqlSafe(format!(
                "SELECT {COLUMNS} FROM email_domain_blocks WHERE domain=$1"
            )))
            .bind(normalized)
            .fetch_optional(pool)
            .await?,
        )
    }

    pub async fn attempts_over_week(
        &self,
        redis: &mut ConnectionManager,
        now: DateTime<Utc>,
    ) -> AppResult<i64> {
        let history = History::new("email_domain_blocks", self.id);
        let mut total = 0;
        for day in history.days(now) {
            total += day.accounts(redis).await?;
        }
        Ok(total)
    }

    pub async fn matches_domain(pool: &PgPool, value: &str) -> AppResult<Vec<EmailDomainBlockRow>> {
        let rows = sqlx::query_as::<_, EmailDomainBlockRow>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM email_domain_blocks WHERE domain LIKE ('%' || $1 || '%') ORDER BY id"
        )))
        .bind(value)
        .fetch_all(pool)
        .await?;
        Ok(rows)
    }

    pub async fn create(
        pool: &PgPool,
        domain: &str,
        allow_with_approval: bool,
        parent_id: Option<i64>,
    ) -> AppResult<EmailDomainBlockRow> {
        let normalized = Self::normalize(domain)?;
        let taken: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM email_domain_blocks WHERE domain = $1)",
        )
        .bind(&normalized)
        .fetch_one(pool)
        .await?;
        if taken {
            return Err(domain_error("taken"));
        }

        let row = sqlx::query_as::<_, EmailDomainBlockRow>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO email_domain_blocks (domain, allow_with_approval, parent_id, created_at, updated_at) \
             VALUES ($1, $2, $3, now(), now()) RETURNING {COLUMNS}"
        )))
        .bind(&normalized)
        .bind(allow_with_approval)
        .bind(parent_id)
        .fetch_one(pool)
        .await
        .map_err(|error| {
            if crate::error::is_unique_violation(&error) {
                domain_error("taken")
            } else {
                AppError::Db(error)
            }
        })?;
        Ok(row)
    }

    pub fn to_log_human_identifier(&self) -> &str {
        &self.domain
    }

    pub async fn paginated_by_id(
        pool: &PgPool,
        limit: i64,
        cursor: crate::models::paginable::Cursor,
    ) -> AppResult<Vec<EmailDomainBlockRow>> {
        let page = crate::models::paginable::to_a_paginated_by_id(limit, cursor, 1);
        let sql = format!(
            "SELECT {COLUMNS} FROM email_domain_blocks WHERE TRUE{}",
            page.sql
        );
        let rows = page
            .fetch_all(
                sqlx::query_as::<_, EmailDomainBlockRow>(sqlx::AssertSqlSafe(&*sql)),
                pool,
            )
            .await?;
        Ok(rows)
    }
}

/// `log_action(action, target)`: the target's class, id and `to_log_human_identifier`.
impl From<&EmailDomainBlockRow> for crate::models::admin_action_log::LogTarget {
    fn from(record: &EmailDomainBlockRow) -> Self {
        Self::new(
            "EmailDomainBlock",
            record.id,
            record.to_log_human_identifier(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> Vec<EmailDomainBlock> {
        vec![
            EmailDomainBlock::new("blocked.com", false),
            EmailDomainBlock::new("approval.com", true),
        ]
    }

    #[test]
    fn an_address_is_matched_by_its_domain_and_every_parent() {
        let store = store();

        assert!(is_blocked(&store, &["user@blocked.com"]));
        assert!(is_blocked(&store, &["user@sub.blocked.com"]));
        assert!(is_blocked(&store, &["user@deep.sub.blocked.com"]));
        assert!(!is_blocked(&store, &["user@clean.com"]));
    }

    #[test]
    fn a_bare_domain_is_accepted() {
        assert!(is_blocked(&store(), &["blocked.com"]));
        assert!(!is_blocked(&store(), &["clean.com"]));
    }

    #[test]
    fn the_approval_flag_partitions_the_rows() {
        let store = store();

        assert!(is_blocked(&store, &["user@blocked.com"]));
        assert!(!requires_approval(&store, &["user@blocked.com"]));

        assert!(!is_blocked(&store, &["user@approval.com"]));
        assert!(requires_approval(&store, &["user@approval.com"]));
    }

    #[test]
    fn an_unparseable_domain_counts_as_blocked() {
        let store = store();

        for input in [
            "a@b@clean.com",
            "user@cl/ean.com",
            "user@clean.com/",
            "",
            " ",
            "user@",
        ] {
            assert!(is_blocked(&store, &[input]), "{input:?} should be blocked");
            assert!(requires_approval(&store, &[input]), "{input:?}");
        }
    }

    #[test]
    fn no_input_at_all_is_not_blocked() {
        let empty: [&str; 0] = [];

        assert!(!is_blocked(&store(), &empty));
        assert!(!requires_approval(&store(), &empty));
    }

    #[test]
    fn any_one_of_several_inputs_is_enough() {
        let store = store();

        assert!(!is_blocked(&store, &["clean.com", "other.com"]));
        assert!(is_blocked(&store, &["clean.com", "blocked.com"]));
        assert!(is_blocked(&store, &["clean.com", "a b"]));
    }

    #[test]
    fn the_domain_is_normalized_the_way_the_column_was() {
        let store = vec![EmailDomainBlock::new("xn--exmple-cua.de", false)];

        assert!(is_blocked(&store, &["user@exämple.de"]));
        assert!(is_blocked(&store, &["user@EXÄMPLE.DE"]));
    }

    #[test]
    fn ascii_whitespace_around_the_domain_is_stripped_not_rejected() {
        let store = store();

        assert!(is_blocked(&store, &["user@ blocked.com"]));
        assert!(!is_blocked(&store, &["user@ clean.com"]));
        assert!(is_blocked(&store, &["user@\u{a0}clean.com"]));
    }

    #[test]
    fn a_trailing_dot_is_normalized_away() {
        assert!(is_blocked(&store(), &["user@blocked.com."]));
    }
}
