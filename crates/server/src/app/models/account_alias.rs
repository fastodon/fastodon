use crate::vendor::ruby_string::is_blank;
use chrono::NaiveDateTime;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};

pub const COLUMNS: &str = "id, account_id, acct, uri, created_at, updated_at";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct AccountAlias {
    pub id: i64,
    pub account_id: i64,
    pub acct: String,
    pub uri: String,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    AcctBlank,
    AcctInvalidDomain(String),
    UriTaken,
    NotFound(String),
    MoveToSelf(String),
}

/// `normalizes :acct, with: ->(acct) { acct.strip.delete_prefix('@') }`, shared by
/// `AccountMigration`, `Form::Redirect` and `Relay`.
pub fn normalize_acct(acct: &str) -> String {
    let stripped = crate::vendor::ruby_string::strip(acct);
    stripped.strip_prefix('@').unwrap_or(stripped).to_owned()
}

pub fn pretty_acct(acct: &str) -> String {
    match acct.split_once('@') {
        Some((username, domain)) => {
            format!("{username}@{}", crate::vendor::idna2003::to_unicode(domain))
        }
        None => acct.to_owned(),
    }
}

pub fn validate(
    acct: &str,
    uri: &str,
    own_uri: &str,
    uri_taken: bool,
    not_found: &str,
    move_to_self: &str,
) -> Vec<Error> {
    let mut errors = Vec::new();
    if is_blank(acct) {
        errors.push(Error::AcctBlank);
    }
    if let Some(false) = crate::validators::domain_validator::is_compliant_acct(acct) {
        let domain = acct.split_once('@').map(|(_, domain)| domain).unwrap_or("");
        errors.push(Error::AcctInvalidDomain(domain.to_owned()));
    }
    if uri_taken {
        errors.push(Error::UriTaken);
    }
    if is_blank(uri) {
        errors.push(Error::NotFound(not_found.to_owned()));
    } else if uri == own_uri {
        errors.push(Error::MoveToSelf(move_to_self.to_owned()));
    }
    errors
}

impl Error {
    pub fn attribute(&self) -> &'static str {
        match self {
            Self::UriTaken => "uri",
            _ => "acct",
        }
    }

    pub fn message(&self, blank: &str, invalid: &str, taken: &str) -> String {
        match self {
            Self::AcctBlank => blank.to_owned(),
            Self::AcctInvalidDomain(_) => invalid.to_owned(),
            Self::UriTaken => taken.to_owned(),
            Self::NotFound(message) | Self::MoveToSelf(message) => message.clone(),
        }
    }
}

impl AccountAlias {
    pub async fn all_for_account(pool: &PgPool, account_id: i64) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM account_aliases WHERE account_id = $1 ORDER BY id DESC"
        )))
        .bind(account_id)
        .fetch_all(pool)
        .await?)
    }

    pub async fn find_for_account(pool: &PgPool, account_id: i64, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM account_aliases WHERE account_id = $1 AND id = $2"
        )))
        .bind(account_id)
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub fn pretty_acct(&self) -> String {
        pretty_acct(&self.acct)
    }

    pub async fn create(
        pool: &PgPool,
        redis: &mut redis::aio::ConnectionManager,
        account_id: i64,
        acct: &str,
        uri: &str,
    ) -> AppResult<Self> {
        let mut transaction = pool.begin().await?;
        let record = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO account_aliases (account_id, acct, uri, created_at, updated_at) \
             VALUES ($1, $2, $3, (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
        )))
        .bind(account_id)
        .bind(acct)
        .bind(uri)
        .fetch_one(&mut *transaction)
        .await?;

        sqlx::query(
            "UPDATE accounts SET also_known_as = COALESCE(also_known_as, ARRAY[]::text[]) || $1, \
             updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $2",
        )
        .bind(vec![uri.to_owned()])
        .bind(account_id)
        .execute(&mut *transaction)
        .await?;

        transaction.commit().await?;
        crate::models::account::updated(redis, account_id, true).await?;
        Ok(record)
    }

    pub async fn destroy(
        self,
        pool: &PgPool,
        redis: &mut redis::aio::ConnectionManager,
    ) -> AppResult<()> {
        let mut transaction = pool.begin().await?;
        sqlx::query("DELETE FROM account_aliases WHERE id = $1")
            .bind(self.id)
            .execute(&mut *transaction)
            .await?;
        sqlx::query(
            "UPDATE accounts SET also_known_as = array_remove(also_known_as, $1), \
             updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $2",
        )
        .bind(&self.uri)
        .bind(self.account_id)
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        crate::models::account::updated(redis, self.account_id, true).await
    }

    pub async fn uri_taken(pool: &PgPool, account_id: i64, uri: &str) -> AppResult<bool> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM account_aliases WHERE account_id = $1 AND uri = $2)",
        )
        .bind(account_id)
        .bind(uri)
        .fetch_one(pool)
        .await?)
    }
}
