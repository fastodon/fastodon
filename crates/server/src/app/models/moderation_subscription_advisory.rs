//! `ModerationSubscriptionAdvisory`: what a moderation subscription advises for a target.

use chrono::NaiveDateTime;
use sqlx::PgPool;

use crate::error::AppResult;

/// `enum :action, { accept: 0, reject: 1, limit: 2 }, suffix: :action`; `ACTIONS`.
pub const ACTIONS: [&str; 3] = ["accept", "reject", "limit"];

/// `enum :target_type, { domain: 0 }, suffix: :target_type`; `TARGET_TYPES`.
pub const TARGET_TYPES: [&str; 1] = ["domain"];

pub const COLUMNS: &str = "moderation_subscription_advisories.id, \
                           moderation_subscription_advisories.moderation_subscription_id, \
                           moderation_subscription_advisories.action, \
                           moderation_subscription_advisories.target_type, \
                           moderation_subscription_advisories.target_key, \
                           moderation_subscription_advisories.created_at, \
                           moderation_subscription_advisories.updated_at";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Advisory {
    pub id: i64,
    pub moderation_subscription_id: i64,
    pub action: i32,
    pub target_type: i32,
    pub target_key: String,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

pub fn action_name(value: i32) -> Option<&'static str> {
    usize::try_from(value)
        .ok()
        .and_then(|index| ACTIONS.get(index).copied())
}

pub fn action_value(name: &str) -> Option<i32> {
    ACTIONS
        .iter()
        .position(|action| *action == name)
        .and_then(|index| i32::try_from(index).ok())
}

pub fn target_type_name(value: i32) -> Option<&'static str> {
    usize::try_from(value)
        .ok()
        .and_then(|index| TARGET_TYPES.get(index).copied())
}

pub fn target_type_value(name: &str) -> Option<i32> {
    TARGET_TYPES
        .iter()
        .position(|target_type| *target_type == name)
        .and_then(|index| i32::try_from(index).ok())
}

impl Advisory {
    pub fn action_name(&self) -> Option<&'static str> {
        action_name(self.action)
    }

    pub fn target_type_name(&self) -> Option<&'static str> {
        target_type_name(self.target_type)
    }

    /// `subscription.advisories.where(action: actions)`.
    pub async fn for_subscription(
        pool: &PgPool,
        subscription_id: i64,
        actions: &[&str],
    ) -> AppResult<Vec<Self>> {
        let actions: Vec<i32> = actions
            .iter()
            .filter_map(|name| action_value(name))
            .collect();
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM moderation_subscription_advisories \
             WHERE moderation_subscription_id = $1 AND action = ANY($2)"
        )))
        .bind(subscription_id)
        .bind(&actions)
        .fetch_all(pool)
        .await?)
    }

    /// `@moderation_subscription.advisories.order(id: :asc).page(page)`, and the total.
    pub async fn page_for_subscription(
        pool: &PgPool,
        subscription_id: i64,
        limit: i64,
        offset: i64,
    ) -> AppResult<(Vec<Self>, i64)> {
        let rows = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM moderation_subscription_advisories \
             WHERE moderation_subscription_id = $1 ORDER BY id ASC LIMIT $2 OFFSET $3"
        )))
        .bind(subscription_id)
        .bind(limit)
        .bind(offset)
        .fetch_all(pool)
        .await?;
        let total = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM moderation_subscription_advisories \
             WHERE moderation_subscription_id = $1",
        )
        .bind(subscription_id)
        .fetch_one(pool)
        .await?;
        Ok((rows, total))
    }

    /// The domain advisories for the targets, each with its subscription's priority; the
    /// `joins(:moderation_subscription)` of the suggestions index.
    pub async fn for_domains(
        pool: &PgPool,
        domains: &[String],
    ) -> AppResult<Vec<(Self, Option<i32>)>> {
        if domains.is_empty() {
            return Ok(Vec::new());
        }
        Ok(sqlx::query_as::<_, PriorityRow>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS}, moderation_subscriptions.priority AS subscription_priority \
             FROM moderation_subscription_advisories \
             INNER JOIN moderation_subscriptions \
               ON moderation_subscriptions.id = moderation_subscription_advisories.moderation_subscription_id \
             WHERE moderation_subscription_advisories.target_type = $1 \
               AND moderation_subscription_advisories.target_key = ANY($2)"
        )))
        .bind(target_type_value("domain"))
        .bind(domains)
        .fetch_all(pool)
        .await?
        .into_iter()
        .map(|row| (row.advisory, row.subscription_priority))
        .collect())
    }

    /// `ModerationSubscriptionAdvisory.domain_target_type.where(target_key:)
    /// .by_subscription_priority`.
    pub async fn for_domain_by_priority(pool: &PgPool, domain: &str) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM moderation_subscription_advisories \
             LEFT OUTER JOIN moderation_subscriptions \
               ON moderation_subscriptions.id = moderation_subscription_advisories.moderation_subscription_id \
             WHERE moderation_subscription_advisories.target_type = $1 \
               AND moderation_subscription_advisories.target_key = $2 \
             ORDER BY moderation_subscriptions.priority ASC"
        )))
        .bind(target_type_value("domain"))
        .bind(domain)
        .fetch_all(pool)
        .await?)
    }

    /// `superseding_advisories(self).exists?`: the same advice from a subscription of a
    /// strictly lower priority number.
    pub async fn superseded(&self, pool: &PgPool, priority: Option<i32>) -> AppResult<bool> {
        Ok(sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM moderation_subscription_advisories \
             INNER JOIN moderation_subscriptions \
               ON moderation_subscriptions.id = moderation_subscription_advisories.moderation_subscription_id \
             WHERE moderation_subscription_advisories.target_type = $1 \
               AND moderation_subscription_advisories.target_key = $2 \
               AND moderation_subscription_advisories.action = $3 \
               AND moderation_subscriptions.priority < $4)",
        )
        .bind(self.target_type)
        .bind(&self.target_key)
        .bind(self.action)
        .bind(priority)
        .fetch_one(pool)
        .await?)
    }

    /// `conflicting_advisories(self).exists?`: different advice from another subscription of
    /// a priority number at most this one's.
    pub async fn conflicted(&self, pool: &PgPool, priority: Option<i32>) -> AppResult<bool> {
        Ok(sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM moderation_subscription_advisories \
             INNER JOIN moderation_subscriptions \
               ON moderation_subscriptions.id = moderation_subscription_advisories.moderation_subscription_id \
             WHERE moderation_subscription_advisories.target_type = $1 \
               AND moderation_subscription_advisories.target_key = $2 \
               AND moderation_subscriptions.priority <= $3 \
               AND moderation_subscription_advisories.action != $4 \
               AND moderation_subscription_advisories.moderation_subscription_id != $5)",
        )
        .bind(self.target_type)
        .bind(&self.target_key)
        .bind(priority)
        .bind(self.action)
        .bind(self.moderation_subscription_id)
        .fetch_one(pool)
        .await?)
    }
}

#[derive(sqlx::FromRow)]
struct PriorityRow {
    #[sqlx(flatten)]
    advisory: Advisory,
    subscription_priority: Option<i32>,
}

/// An advisory row for `upsert_all`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewAdvisory {
    pub target_key: String,
    pub target_type: &'static str,
    pub moderation_subscription_id: i64,
    pub action: &'static str,
}

/// `ModerationSubscriptionAdvisory.upsert_all(advisories, unique_by: [:target_type,
/// :target_key, :moderation_subscription_id])`. Like `INSERT ... ON CONFLICT DO UPDATE`, a
/// batch naming one target twice fails.
pub async fn upsert_all(pool: &PgPool, advisories: &[NewAdvisory]) -> AppResult<()> {
    if advisories.is_empty() {
        return Ok(());
    }
    let mut builder = sqlx::QueryBuilder::new(
        "INSERT INTO moderation_subscription_advisories \
         (target_key, target_type, moderation_subscription_id, action, created_at, updated_at) ",
    );
    builder.push_values(advisories, |mut row, advisory| {
        row.push_bind(&advisory.target_key)
            .push_bind(target_type_value(advisory.target_type))
            .push_bind(advisory.moderation_subscription_id)
            .push_bind(action_value(advisory.action))
            .push("(now() AT TIME ZONE 'UTC')")
            .push("(now() AT TIME ZONE 'UTC')");
    });
    builder.push(
        " ON CONFLICT (target_type, target_key, moderation_subscription_id) DO UPDATE SET \
         action = excluded.action, \
         updated_at = (CASE WHEN (moderation_subscription_advisories.action IS NOT DISTINCT FROM excluded.action) \
                       THEN moderation_subscription_advisories.updated_at ELSE excluded.updated_at END)",
    );
    builder.build().execute(pool).await?;
    Ok(())
}

/// `subscription.advisories.where(target_type:).where.not(target_key: keys).delete_all`.
pub async fn delete_others(
    pool: &PgPool,
    subscription_id: i64,
    target_type: &str,
    keep: &[String],
) -> AppResult<()> {
    sqlx::query(
        "DELETE FROM moderation_subscription_advisories \
         WHERE moderation_subscription_id = $1 AND target_type = $2 \
           AND NOT (target_key = ANY($3))",
    )
    .bind(subscription_id)
    .bind(target_type_value(target_type))
    .bind(keep)
    .execute(pool)
    .await?;
    Ok(())
}

/// `subscription.advisories.delete_all`.
pub async fn delete_for_subscription(pool: &PgPool, subscription_id: i64) -> AppResult<()> {
    sqlx::query(
        "DELETE FROM moderation_subscription_advisories WHERE moderation_subscription_id = $1",
    )
    .bind(subscription_id)
    .execute(pool)
    .await?;
    Ok(())
}

/// `subscription.advisories.domain_target_type.where(action: actions).pluck(:target_key)`.
pub async fn domain_keys(
    pool: &PgPool,
    subscription_id: i64,
    actions: &[&str],
) -> AppResult<Vec<String>> {
    let actions: Vec<i32> = actions
        .iter()
        .filter_map(|name| action_value(name))
        .collect();
    Ok(sqlx::query_scalar::<_, String>(
        "SELECT target_key FROM moderation_subscription_advisories \
         WHERE moderation_subscription_id = $1 AND target_type = $2 AND action = ANY($3)",
    )
    .bind(subscription_id)
    .bind(target_type_value("domain"))
    .bind(&actions)
    .fetch_all(pool)
    .await?)
}
