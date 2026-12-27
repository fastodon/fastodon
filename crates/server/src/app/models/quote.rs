use crate::vendor::ruby_string::is_blank;
use chrono::NaiveDateTime;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};

pub const BACKGROUND_REFRESH_INTERVAL_SECONDS: i64 = 7 * 24 * 60 * 60;
pub const REFRESH_DEADLINE_SECONDS: i64 = 6 * 60 * 60;

pub const COLUMNS: &str = "id, account_id, activity_uri, approval_uri, created_at, legacy, \
     quoted_account_id, quoted_status_id, state, status_id, updated_at";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Pending,
    Accepted,
    Rejected,
    Revoked,
    Deleted,
}

impl State {
    pub fn from_value(value: i32) -> Option<Self> {
        match value {
            0 => Some(Self::Pending),
            1 => Some(Self::Accepted),
            2 => Some(Self::Rejected),
            3 => Some(Self::Revoked),
            4 => Some(Self::Deleted),
            _ => None,
        }
    }

    pub fn value(self) -> i32 {
        match self {
            Self::Pending => 0,
            Self::Accepted => 1,
            Self::Rejected => 2,
            Self::Revoked => 3,
            Self::Deleted => 4,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Accepted => "accepted",
            Self::Rejected => "rejected",
            Self::Revoked => "revoked",
            Self::Deleted => "deleted",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Quote {
    pub id: i64,
    pub account_id: i64,
    pub activity_uri: Option<String>,
    pub approval_uri: Option<String>,
    pub created_at: NaiveDateTime,
    pub legacy: bool,
    pub quoted_account_id: Option<i64>,
    pub quoted_status_id: Option<i64>,
    pub state: i32,
    pub status_id: i64,
    pub updated_at: NaiveDateTime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    ActivityUriBlank,
    ApprovalUriPresent,
    VisibilityMismatch,
    ReblogUnallowed,
}

pub const MODEL_NAME: &str = "quote";

impl crate::app::lib::validation_error_formatter::ToEntry for Error {
    fn entry(self) -> crate::app::lib::validation_error_formatter::Entry {
        match self {
            Self::ActivityUriBlank => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "activity_uri",
                "blank",
            ),
            Self::ApprovalUriPresent => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "approval_uri",
                "present",
            ),
            Self::VisibilityMismatch | Self::ReblogUnallowed => {
                crate::app::lib::validation_error_formatter::Entry::new(
                    MODEL_NAME,
                    "quoted_status_id",
                    "invalid",
                )
            }
        }
    }
}

pub struct Facts {
    pub account_local: bool,
    pub quoted_account_local: Option<bool>,
    pub quoted_status_distributable: Option<bool>,
    pub quoted_status_is_reblog: Option<bool>,
}

pub fn validate(
    activity_uri: Option<&str>,
    approval_uri: Option<&str>,
    account_id: i64,
    quoted_account_id: Option<i64>,
    facts: &Facts,
) -> Vec<Error> {
    let mut errors = Vec::new();

    let quoted_remote = facts.quoted_account_local == Some(false);
    if facts.account_local && quoted_remote && activity_uri.is_none_or(is_blank) {
        errors.push(Error::ActivityUriBlank);
    }

    if facts.quoted_account_local == Some(true) && approval_uri.is_some_and(|uri| !is_blank(uri)) {
        errors.push(Error::ApprovalUriPresent);
    }

    if Some(account_id) != quoted_account_id && facts.quoted_status_distributable == Some(false) {
        errors.push(Error::VisibilityMismatch);
    }

    if facts.quoted_status_is_reblog == Some(true) {
        errors.push(Error::ReblogUnallowed);
    }

    errors
}

pub fn activity_uri_for(account_uri: &str, uuid: &str) -> String {
    format!("{account_uri}/quote_requests/{uuid}")
}

pub fn parent_cache_keys(status_id: i64) -> [String; 2] {
    [
        format!("v3:statuses/{status_id}"),
        format!("statuses/show:v3:statuses/{status_id}"),
    ]
}

impl Quote {
    pub fn state(&self) -> Option<State> {
        State::from_value(self.state)
    }

    pub fn is_accepted(&self) -> bool {
        self.state() == Some(State::Accepted)
    }

    pub fn is_revoked(&self) -> bool {
        self.state() == Some(State::Revoked)
    }

    pub fn is_acceptable(&self) -> bool {
        self.is_accepted() || !self.legacy
    }

    pub fn sign(&self) -> bool {
        true
    }

    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Option<Self>> {
        crate::models::application_record::find_by_id(pool, "quotes", COLUMNS, id).await
    }

    pub async fn find_by_status(pool: &PgPool, status_id: i64) -> AppResult<Option<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM quotes WHERE status_id = $1"
        )))
        .bind(status_id)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn accept(
        &mut self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        approval_uri: Option<&str>,
    ) -> AppResult<()> {
        let was = self.state;
        let row = match approval_uri.filter(|uri| !is_blank(uri)) {
            Some(uri) => {
                sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
                    "UPDATE quotes SET state = $2, approval_uri = $3, \
                     updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1 RETURNING {COLUMNS}"
                )))
                .bind(self.id)
                .bind(State::Accepted.value())
                .bind(uri)
                .fetch_one(pool)
                .await?
            }
            None => {
                sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
                    "UPDATE quotes SET state = $2, updated_at = (now() AT TIME ZONE 'UTC') \
                     WHERE id = $1 RETURNING {COLUMNS}"
                )))
                .bind(self.id)
                .bind(State::Accepted.value())
                .fetch_one(pool)
                .await?
            }
        };

        let changed = row.state != was;
        *self = row;
        self.apply_counter_change(pool, was).await?;

        if changed {
            self.reset_parent_cache(redis).await?;
        }
        Ok(())
    }

    pub async fn reject(&mut self, pool: &PgPool) -> AppResult<()> {
        let was = self.state;
        let next = if self.is_accepted() {
            State::Revoked
        } else if self.is_revoked() {
            return Ok(());
        } else {
            State::Rejected
        };

        let row = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE quotes SET state = $2, approval_uri = NULL, \
             updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(next.value())
        .fetch_one(pool)
        .await?;

        *self = row;
        self.apply_counter_change(pool, was).await
    }

    /// `destroy`: its notification goes along, and an accepted quote stops counting.
    pub async fn destroy(&self, pool: &PgPool) -> AppResult<()> {
        if let Some(notification) =
            crate::models::notification::NotificationRow::find_by_activity(pool, "Quote", self.id)
                .await?
        {
            notification.destroy(pool).await?;
        }
        sqlx::query("DELETE FROM quotes WHERE id = $1")
            .bind(self.id)
            .execute(pool)
            .await?;
        if let (true, Some(quoted_status_id)) = (self.is_accepted(), self.quoted_status_id) {
            let local = quoted_status_local(pool, quoted_status_id).await?;
            crate::models::status_stat::decrement_count(
                pool,
                quoted_status_id,
                local,
                crate::models::status::Counter::Quotes,
            )
            .await?;
        }
        Ok(())
    }

    /// `update(approval_uri: nil, state: :pending, legacy:)`, keeping the counter caches.
    pub async fn reset_to_pending(&self, pool: &PgPool, legacy: bool) -> AppResult<Self> {
        let row = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE quotes SET approval_uri = NULL, state = $2, legacy = $3, \
             updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(State::Pending.value())
        .bind(legacy)
        .fetch_one(pool)
        .await?;
        row.apply_counter_change(pool, self.state).await?;
        Ok(row)
    }

    pub async fn apply_counter_change(&self, pool: &PgPool, was: i32) -> AppResult<()> {
        if self.legacy || self.state == was {
            return Ok(());
        }
        let Some(quoted_status_id) = self.quoted_status_id else {
            return Ok(());
        };
        let local = quoted_status_local(pool, quoted_status_id).await?;
        if self.is_accepted() {
            crate::models::status_stat::increment_count(
                pool,
                quoted_status_id,
                local,
                crate::models::status::Counter::Quotes,
            )
            .await?;
        } else {
            crate::models::status_stat::decrement_count(
                pool,
                quoted_status_id,
                local,
                crate::models::status::Counter::Quotes,
            )
            .await?;
        }
        Ok(())
    }

    pub async fn reset_parent_cache(&self, redis: &mut ConnectionManager) -> AppResult<()> {
        crate::config::cache::delete_multi(redis, parent_cache_keys(self.status_id)).await
    }

    pub async fn ensure_quoted_access(&self, pool: &PgPool) -> AppResult<()> {
        let Some(quoted_account_id) = self.quoted_account_id else {
            return Ok(());
        };
        match crate::models::mention::Mention::create(pool, quoted_account_id, self.status_id, true)
            .await
        {
            Ok(_) => Ok(()),
            Err(AppError::Validation(_)) => Ok(()),
            Err(AppError::Db(ref error)) if crate::error::is_unique_violation(error) => Ok(()),
            Err(error) => Err(error),
        }
    }

    pub async fn touch(&mut self, pool: &PgPool, now: NaiveDateTime) -> AppResult<()> {
        sqlx::query("UPDATE quotes SET updated_at = $2 WHERE id = $1")
            .bind(self.id)
            .bind(now)
            .execute(pool)
            .await?;
        self.updated_at = now;
        Ok(())
    }

    pub fn is_stale(&self, now: NaiveDateTime) -> bool {
        self.quoted_status_id.is_some()
            && self
                .approval_uri
                .as_deref()
                .is_some_and(|uri| !is_blank(uri))
            && (now - self.updated_at).num_seconds() >= BACKGROUND_REFRESH_INTERVAL_SECONDS
    }

    pub async fn schedule_refresh_if_stale(
        &self,
        redis: &mut ConnectionManager,
        now: NaiveDateTime,
        delay_seconds: i64,
    ) -> AppResult<()> {
        if !self.is_stale(now) {
            return Ok(());
        }
        crate::app::workers::perform_in(
            redis,
            crate::app::workers::activitypub_quote_refresh(),
            delay_seconds as f64,
            vec![serde_json::json!(self.id)],
        )
        .await?;
        Ok(())
    }
}

async fn quoted_status_local(pool: &PgPool, status_id: i64) -> AppResult<bool> {
    Ok(
        sqlx::query_scalar::<_, Option<String>>("SELECT uri FROM statuses WHERE id = $1")
            .bind(status_id)
            .fetch_optional(pool)
            .await?
            .map(|uri| uri.is_none())
            .unwrap_or(true),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts() -> Facts {
        Facts {
            account_local: true,
            quoted_account_local: Some(true),
            quoted_status_distributable: Some(true),
            quoted_status_is_reblog: Some(false),
        }
    }

    #[test]
    fn the_states_are_the_ones_the_enum_declares() {
        for (value, state) in [
            (0, State::Pending),
            (1, State::Accepted),
            (2, State::Rejected),
            (3, State::Revoked),
            (4, State::Deleted),
        ] {
            assert_eq!(State::from_value(value), Some(state));
            assert_eq!(state.value(), value);
        }
        assert_eq!(State::from_value(5), None);
        assert_eq!(State::Revoked.name(), "revoked");
    }

    #[test]
    fn a_local_quote_of_a_remote_account_needs_its_activity_uri() {
        let remote = Facts {
            quoted_account_local: Some(false),
            ..facts()
        };
        assert_eq!(
            validate(None, None, 1, Some(2), &remote),
            vec![Error::ActivityUriBlank]
        );
        assert!(validate(
            Some("https://a/quote_requests/x"),
            None,
            1,
            Some(2),
            &remote
        )
        .is_empty());

        let remote_author = Facts {
            account_local: false,
            ..remote
        };
        assert!(validate(None, None, 1, Some(2), &remote_author).is_empty());
    }

    #[test]
    fn a_local_quoted_account_may_not_carry_an_approval_uri() {
        assert_eq!(
            validate(None, Some("https://a/approvals/1"), 1, Some(2), &facts()),
            vec![Error::ApprovalUriPresent]
        );
        assert!(validate(None, Some("  "), 1, Some(2), &facts()).is_empty());
    }

    #[test]
    fn a_non_distributable_or_reblogged_quoted_status_is_rejected() {
        let hidden = Facts {
            quoted_status_distributable: Some(false),
            ..facts()
        };
        assert_eq!(
            validate(None, None, 1, Some(2), &hidden),
            vec![Error::VisibilityMismatch]
        );
        assert!(
            validate(None, None, 1, Some(1), &hidden).is_empty(),
            "quoting yourself skips the visibility check"
        );
        assert!(
            validate(
                None,
                None,
                1,
                None,
                &Facts {
                    quoted_status_distributable: None,
                    ..facts()
                }
            )
            .is_empty(),
            "no quoted status, no visibility check"
        );

        let reblog = Facts {
            quoted_status_is_reblog: Some(true),
            ..facts()
        };
        assert_eq!(
            validate(None, None, 1, Some(2), &reblog),
            vec![Error::ReblogUnallowed]
        );
    }

    #[test]
    fn only_a_non_legacy_or_accepted_quote_is_acceptable() {
        let stamp = chrono::DateTime::from_timestamp(1_700_000_000, 0)
            .unwrap()
            .naive_utc();
        let quote = Quote {
            id: 1,
            account_id: 1,
            activity_uri: None,
            approval_uri: None,
            created_at: stamp,
            legacy: true,
            quoted_account_id: Some(2),
            quoted_status_id: Some(3),
            state: State::Pending.value(),
            status_id: 4,
            updated_at: stamp,
        };
        assert!(!quote.is_acceptable());
        assert!(Quote {
            state: State::Accepted.value(),
            ..quote.clone()
        }
        .is_acceptable());
        assert!(Quote {
            legacy: false,
            ..quote.clone()
        }
        .is_acceptable());

        assert!(!quote.is_stale(stamp));
        let fresh = Quote {
            approval_uri: Some("https://a/approvals/1".to_owned()),
            ..quote.clone()
        };
        assert!(!fresh.is_stale(stamp));
        assert!(fresh.is_stale(stamp + chrono::Duration::weeks(1)));
        assert!(!Quote {
            quoted_status_id: None,
            ..fresh
        }
        .is_stale(stamp + chrono::Duration::weeks(1)));
    }

    #[test]
    fn the_uris_and_cache_keys_are_the_ones_upstream_builds() {
        assert_eq!(
            activity_uri_for("https://example.com/users/alice", "abc"),
            "https://example.com/users/alice/quote_requests/abc"
        );
        assert_eq!(
            parent_cache_keys(7),
            ["v3:statuses/7", "statuses/show:v3:statuses/7"]
        );
    }
}
