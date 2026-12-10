use chrono::NaiveDateTime;
use sqlx::PgPool;

use crate::error::AppResult;

pub const MAX_MEANINGFUL_COUNT: i64 = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Policy {
    Accept,
    Filter,
    Drop,
}

impl Policy {
    pub const ALL: [Policy; 3] = [Self::Accept, Self::Filter, Self::Drop];

    pub fn name(self) -> &'static str {
        match self {
            Self::Accept => "accept",
            Self::Filter => "filter",
            Self::Drop => "drop",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "accept" => Some(Self::Accept),
            "filter" => Some(Self::Filter),
            "drop" => Some(Self::Drop),
            _ => None,
        }
    }

    pub fn value(self) -> i32 {
        match self {
            Self::Accept => 0,
            Self::Filter => 1,
            Self::Drop => 2,
        }
    }

    pub fn from_value(value: i32) -> Option<Self> {
        match value {
            0 => Some(Self::Accept),
            1 => Some(Self::Filter),
            2 => Some(Self::Drop),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct PolicyChanges {
    pub for_not_following: Option<Policy>,
    pub for_not_followers: Option<Policy>,
    pub for_new_accounts: Option<Policy>,
    pub for_private_mentions: Option<Policy>,
    pub for_limited_accounts: Option<Policy>,
    pub for_bots: Option<Policy>,
}

pub fn compat_filter_value(flag: bool) -> Policy {
    if flag {
        Policy::Filter
    } else {
        Policy::Accept
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Persisted {
    pub id: i64,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PendingCounts {
    pub pending_requests_count: i64,
    pub pending_notifications_count: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationPolicy {
    pub persisted: Option<Persisted>,
    pub account_id: i64,
    pub for_not_following: Policy,
    pub for_not_followers: Policy,
    pub for_new_accounts: Policy,
    pub for_private_mentions: Policy,
    pub for_limited_accounts: Policy,
    pub for_bots: Policy,
}

#[derive(Debug, Clone, sqlx::FromRow)]
struct Row {
    id: i64,
    account_id: i64,
    for_not_following: i32,
    for_not_followers: i32,
    for_new_accounts: i32,
    for_private_mentions: i32,
    for_limited_accounts: i32,
    for_bots: i32,
    created_at: NaiveDateTime,
    updated_at: NaiveDateTime,
}

const COLUMNS: &str = "id, account_id, for_not_following, for_not_followers, for_new_accounts, \
                        for_private_mentions, for_limited_accounts, for_bots, created_at, updated_at";

impl Row {
    fn into_policy(self) -> NotificationPolicy {
        NotificationPolicy {
            persisted: Some(Persisted {
                id: self.id,
                created_at: self.created_at,
                updated_at: self.updated_at,
            }),
            account_id: self.account_id,
            for_not_following: Policy::from_value(self.for_not_following).unwrap_or(Policy::Accept),
            for_not_followers: Policy::from_value(self.for_not_followers).unwrap_or(Policy::Accept),
            for_new_accounts: Policy::from_value(self.for_new_accounts).unwrap_or(Policy::Accept),
            for_private_mentions: Policy::from_value(self.for_private_mentions)
                .unwrap_or(Policy::Accept),
            for_limited_accounts: Policy::from_value(self.for_limited_accounts)
                .unwrap_or(Policy::Accept),
            for_bots: Policy::from_value(self.for_bots).unwrap_or(Policy::Accept),
        }
    }
}

impl NotificationPolicy {
    pub fn new_for_account(account_id: i64) -> Self {
        Self {
            persisted: None,
            account_id,
            for_not_following: Policy::Accept,
            for_not_followers: Policy::Accept,
            for_new_accounts: Policy::Accept,
            for_private_mentions: Policy::Filter,
            for_limited_accounts: Policy::Filter,
            for_bots: Policy::Accept,
        }
    }

    pub async fn find_or_initialize_for_account(pool: &PgPool, account_id: i64) -> AppResult<Self> {
        let row = sqlx::query_as::<_, Row>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM notification_policies WHERE account_id = $1"
        )))
        .bind(account_id)
        .fetch_optional(pool)
        .await?;

        Ok(row.map_or_else(|| Self::new_for_account(account_id), Row::into_policy))
    }

    pub async fn update(&self, pool: &PgPool, changes: PolicyChanges) -> AppResult<Self> {
        let for_not_following = changes.for_not_following.unwrap_or(self.for_not_following);
        let for_not_followers = changes.for_not_followers.unwrap_or(self.for_not_followers);
        let for_new_accounts = changes.for_new_accounts.unwrap_or(self.for_new_accounts);
        let for_private_mentions = changes
            .for_private_mentions
            .unwrap_or(self.for_private_mentions);
        let for_limited_accounts = changes
            .for_limited_accounts
            .unwrap_or(self.for_limited_accounts);
        let for_bots = changes.for_bots.unwrap_or(self.for_bots);

        let unchanged = self.persisted.is_some()
            && for_not_following == self.for_not_following
            && for_not_followers == self.for_not_followers
            && for_new_accounts == self.for_new_accounts
            && for_private_mentions == self.for_private_mentions
            && for_limited_accounts == self.for_limited_accounts
            && for_bots == self.for_bots;

        if unchanged {
            return Ok(self.clone());
        }

        let row = sqlx::query_as::<_, Row>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO notification_policies \
               (account_id, for_not_following, for_not_followers, for_new_accounts, \
                for_private_mentions, for_limited_accounts, for_bots, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, now(), now()) \
             ON CONFLICT (account_id) DO UPDATE SET \
               for_not_following = EXCLUDED.for_not_following, \
               for_not_followers = EXCLUDED.for_not_followers, \
               for_new_accounts = EXCLUDED.for_new_accounts, \
               for_private_mentions = EXCLUDED.for_private_mentions, \
               for_limited_accounts = EXCLUDED.for_limited_accounts, \
               for_bots = EXCLUDED.for_bots, \
               updated_at = now() \
             RETURNING {COLUMNS}"
        )))
        .bind(self.account_id)
        .bind(for_not_following.value())
        .bind(for_not_followers.value())
        .bind(for_new_accounts.value())
        .bind(for_private_mentions.value())
        .bind(for_limited_accounts.value())
        .bind(for_bots.value())
        .fetch_one(pool)
        .await?;

        Ok(row.into_policy())
    }

    pub async fn update_v1_compat(
        &self,
        pool: &PgPool,
        filter_not_following: Option<bool>,
        filter_not_followers: Option<bool>,
        filter_new_accounts: Option<bool>,
        filter_private_mentions: Option<bool>,
        filter_bots: Option<bool>,
    ) -> AppResult<Self> {
        self.update(
            pool,
            PolicyChanges {
                for_not_following: filter_not_following.map(compat_filter_value),
                for_not_followers: filter_not_followers.map(compat_filter_value),
                for_new_accounts: filter_new_accounts.map(compat_filter_value),
                for_private_mentions: filter_private_mentions.map(compat_filter_value),
                for_limited_accounts: None,
                for_bots: filter_bots.map(compat_filter_value),
            },
        )
        .await
    }

    pub async fn summarize(pool: &PgPool, account_id: i64) -> AppResult<PendingCounts> {
        let (pending_requests_count, pending_notifications_count): (i64, i64) = sqlx::query_as(
            "SELECT count(*), coalesce(sum(capped.notifications_count), 0)::bigint \
             FROM ( \
               SELECT nr.notifications_count \
               FROM notification_requests nr \
               INNER JOIN accounts a ON a.id = nr.from_account_id \
               WHERE nr.account_id = $1 AND a.suspended_at IS NULL AND a.requested_deletion_at IS NULL \
               ORDER BY nr.id \
               LIMIT $2 \
             ) AS capped",
        )
        .bind(account_id)
        .bind(MAX_MEANINGFUL_COUNT)
        .fetch_one(pool)
        .await?;

        Ok(PendingCounts {
            pending_requests_count,
            pending_notifications_count,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn policy_round_trips_by_name_and_value() {
        for policy in Policy::ALL {
            assert_eq!(Policy::from_name(policy.name()), Some(policy));
            assert_eq!(Policy::from_value(policy.value()), Some(policy));
        }
        assert_eq!(Policy::Accept.value(), 0);
        assert_eq!(Policy::Filter.value(), 1);
        assert_eq!(Policy::Drop.value(), 2);
    }

    #[test]
    fn policy_rejects_out_of_range_without_crashing() {
        assert_eq!(Policy::from_value(-1), None);
        assert_eq!(Policy::from_value(3), None);
        assert_eq!(Policy::from_value(99), None);
        assert_eq!(Policy::from_name("bogus"), None);
        assert_eq!(Policy::from_name(""), None);
        assert_eq!(Policy::from_name("Accept"), None);
    }

    #[test]
    fn compat_filter_value_maps_true_to_filter_and_false_to_accept() {
        assert_eq!(compat_filter_value(true), Policy::Filter);
        assert_eq!(compat_filter_value(false), Policy::Accept);
    }

    #[test]
    fn max_meaningful_count_matches_the_ruby_constant() {
        assert_eq!(MAX_MEANINGFUL_COUNT, 100);
    }

    #[test]
    fn new_for_account_uses_the_non_uniform_schema_defaults() {
        let policy = NotificationPolicy::new_for_account(42);
        assert!(policy.persisted.is_none());
        assert_eq!(policy.account_id, 42);
        assert_eq!(policy.for_not_following, Policy::Accept);
        assert_eq!(policy.for_not_followers, Policy::Accept);
        assert_eq!(policy.for_new_accounts, Policy::Accept);
        assert_eq!(policy.for_bots, Policy::Accept);
        assert_eq!(policy.for_private_mentions, Policy::Filter);
        assert_eq!(policy.for_limited_accounts, Policy::Filter);
    }
}
