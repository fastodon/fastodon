use crate::vendor::ruby_string::is_blank;
use chrono::{DateTime, Duration, NaiveDateTime, Utc};
use sqlx::PgPool;

use crate::error::AppResult;

pub const COOLDOWN_DAYS: i64 = 30;

pub const COLUMNS: &str =
    "id, account_id, acct, followers_count, target_account_id, created_at, updated_at";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct AccountMigration {
    pub id: i64,
    pub account_id: Option<i64>,
    pub acct: String,
    pub followers_count: i64,
    pub target_account_id: Option<i64>,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    AcctBlank,
    AcctInvalidDomain,
    NotFound(String),
    MissingAlsoKnownAs(String),
    AlreadyMoved(String),
    MoveToSelf(String),
    OnCooldown(String),
    CurrentPasswordInvalid,
    CurrentUsernameInvalid,
}

impl Error {
    pub fn attribute(&self) -> &'static str {
        match self {
            Self::OnCooldown(_) => "base",
            Self::CurrentPasswordInvalid => "current_password",
            Self::CurrentUsernameInvalid => "current_username",
            _ => "acct",
        }
    }

    pub fn message(&self, blank: &str, invalid: &str) -> String {
        match self {
            Self::AcctBlank => blank.to_owned(),
            Self::AcctInvalidDomain => invalid.to_owned(),
            Self::CurrentPasswordInvalid | Self::CurrentUsernameInvalid => invalid.to_owned(),
            Self::NotFound(message)
            | Self::MissingAlsoKnownAs(message)
            | Self::AlreadyMoved(message)
            | Self::MoveToSelf(message)
            | Self::OnCooldown(message) => message.clone(),
        }
    }
}

pub fn normalize_acct(acct: &str) -> String {
    let trimmed = acct.trim();
    trimmed.strip_prefix('@').unwrap_or(trimmed).to_owned()
}

pub fn cooldown_duration_ago(now: DateTime<Utc>) -> NaiveDateTime {
    (now - Duration::days(COOLDOWN_DAYS)).naive_utc()
}

pub struct Messages<'a> {
    pub not_found: &'a str,
    pub missing_also_known_as: &'a str,
    pub already_moved: &'a str,
    pub move_to_self: &'a str,
    pub on_cooldown: &'a str,
}

pub struct Target<'a> {
    pub id: i64,
    pub also_known_as: &'a [String],
}

pub fn validate(
    acct: &str,
    account_id: i64,
    account_uri: &str,
    account_moved_to: Option<i64>,
    target: Option<&Target<'_>>,
    on_cooldown: bool,
    messages: &Messages<'_>,
) -> Vec<Error> {
    let mut errors = Vec::new();
    if on_cooldown {
        errors.push(Error::OnCooldown(messages.on_cooldown.to_owned()));
    }
    if is_blank(acct) {
        errors.push(Error::AcctBlank);
    }
    if let Some(false) = crate::validators::domain_validator::is_compliant_acct(acct) {
        errors.push(Error::AcctInvalidDomain);
    }
    match target {
        None => errors.push(Error::NotFound(messages.not_found.to_owned())),
        Some(target) => {
            if !target
                .also_known_as
                .iter()
                .any(|known| known == account_uri)
            {
                errors.push(Error::MissingAlsoKnownAs(
                    messages.missing_also_known_as.to_owned(),
                ));
            }
            if account_moved_to == Some(target.id) {
                errors.push(Error::AlreadyMoved(messages.already_moved.to_owned()));
            }
            if account_id == target.id {
                errors.push(Error::MoveToSelf(messages.move_to_self.to_owned()));
            }
        }
    }
    errors
}

impl AccountMigration {
    pub async fn all_for_account(pool: &PgPool, account_id: i64) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM account_migrations WHERE account_id = $1 ORDER BY id DESC"
        )))
        .bind(account_id)
        .fetch_all(pool)
        .await?)
    }

    pub async fn within_cooldown(
        pool: &PgPool,
        account_id: i64,
        now: DateTime<Utc>,
    ) -> AppResult<Option<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM account_migrations \
             WHERE account_id = $1 AND created_at >= $2 ORDER BY id LIMIT 1"
        )))
        .bind(account_id)
        .bind(cooldown_duration_ago(now))
        .fetch_optional(pool)
        .await?)
    }

    pub fn cooldown_at(&self) -> NaiveDateTime {
        self.created_at + Duration::days(COOLDOWN_DAYS)
    }

    pub fn remaining_cooldown_days(&self, now: DateTime<Utc>) -> i64 {
        let seconds = (self.cooldown_at() - now.naive_utc()).num_seconds();
        let day = 86_400;
        if seconds <= 0 {
            seconds / day
        } else {
            (seconds + day - 1) / day
        }
    }

    pub async fn create(
        pool: &PgPool,
        account_id: i64,
        acct: &str,
        target_account_id: i64,
        followers_count: i64,
    ) -> AppResult<Self> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO account_migrations \
             (account_id, acct, followers_count, target_account_id, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
        )))
        .bind(account_id)
        .bind(acct)
        .bind(followers_count)
        .bind(target_account_id)
        .fetch_one(pool)
        .await?)
    }
}
