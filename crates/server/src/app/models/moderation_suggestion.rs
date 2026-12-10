//! `ModerationSuggestion`: an action a moderation subscription suggests for a target.

use chrono::NaiveDateTime;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};
use crate::models::moderation_subscription_advisory::target_type_value;

/// `enum :state, { new: 0, mailed: 1, applied: 2, dismissed: 3 }, prefix: :state`.
pub const STATES: [(&str, i32); 4] = [("new", 0), ("mailed", 1), ("applied", 2), ("dismissed", 3)];

/// `enum :action, { retract: -1, accept: 0, reject: 1, limit: 2 }, suffix: :action`.
pub const ACTIONS: [(&str, i32); 4] = [("retract", -1), ("accept", 0), ("reject", 1), ("limit", 2)];

pub const COLUMNS: &str =
    "id, moderation_subscription_id, state, action, target_type, target_key, \
                           created_at, updated_at";

pub fn state_value(name: &str) -> Option<i32> {
    STATES
        .iter()
        .find(|(state, _)| *state == name)
        .map(|(_, value)| *value)
}

pub fn action_value(name: &str) -> Option<i32> {
    ACTIONS
        .iter()
        .find(|(action, _)| *action == name)
        .map(|(_, value)| *value)
}

pub fn action_name(value: i32) -> Option<&'static str> {
    ACTIONS
        .iter()
        .find(|(_, candidate)| *candidate == value)
        .map(|(name, _)| *name)
}

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Suggestion {
    pub id: i64,
    pub moderation_subscription_id: Option<i64>,
    pub state: i32,
    pub action: i32,
    pub target_type: i32,
    pub target_key: String,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

impl Suggestion {
    pub fn action_name(&self) -> Option<&'static str> {
        action_name(self.action)
    }

    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM moderation_suggestions WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    /// `find_by(target_type:, target_key:, action:)`.
    pub async fn find_by_target(
        pool: &PgPool,
        target_type: &str,
        target_key: &str,
        action: &str,
    ) -> AppResult<Option<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM moderation_suggestions \
             WHERE target_type = $1 AND target_key = $2 AND action = $3 LIMIT 1"
        )))
        .bind(target_type_value(target_type))
        .bind(target_key)
        .bind(action_value(action))
        .fetch_optional(pool)
        .await?)
    }

    /// `pending_review.reorder(target_type: :asc, target_key: :asc).distinct
    /// .pluck(:target_type, :target_key)`.
    pub async fn pending_targets(pool: &PgPool) -> AppResult<Vec<(i32, String)>> {
        Ok(sqlx::query_as::<_, (i32, String)>(
            "SELECT DISTINCT target_type, target_key FROM moderation_suggestions \
             WHERE state IN (0, 1) ORDER BY target_type ASC, target_key ASC",
        )
        .fetch_all(pool)
        .await?)
    }

    /// The suggestions, of any state, for the domain targets. Upstream leaves their order to
    /// the database; they come by id here.
    pub async fn for_domains(pool: &PgPool, domains: &[String]) -> AppResult<Vec<Self>> {
        if domains.is_empty() {
            return Ok(Vec::new());
        }
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM moderation_suggestions \
             WHERE target_type = $1 AND target_key = ANY($2) ORDER BY id"
        )))
        .bind(target_type_value("domain"))
        .bind(domains)
        .fetch_all(pool)
        .await?)
    }

    /// `ModerationSuggestion.domain_target_type.pending_review.where(target_key: domain)`.
    pub async fn pending_for_domain(pool: &PgPool, domain: &str) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM moderation_suggestions \
             WHERE target_type = $1 AND state IN (0, 1) AND target_key = $2"
        )))
        .bind(target_type_value("domain"))
        .bind(domain)
        .fetch_all(pool)
        .await?)
    }

    /// Dismisses every suggestion for this suggestion's target.
    pub async fn dismiss_target(&self, pool: &PgPool) -> AppResult<()> {
        sqlx::query(
            "UPDATE moderation_suggestions SET state = $3 WHERE target_type = $1 AND target_key = $2",
        )
        .bind(self.target_type)
        .bind(&self.target_key)
        .bind(state_value("dismissed"))
        .execute(pool)
        .await?;
        Ok(())
    }

    /// `destroy`.
    pub async fn destroy(&self, pool: &PgPool) -> AppResult<()> {
        sqlx::query("DELETE FROM moderation_suggestions WHERE id = $1")
            .bind(self.id)
            .execute(pool)
            .await?;
        Ok(())
    }
}

/// A suggestion row for `upsert_all` / `upsert`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewSuggestion {
    pub target_type: &'static str,
    pub target_key: String,
    pub action: &'static str,
    pub moderation_subscription_id: Option<i64>,
}

/// `ModerationSuggestion.upsert_all(rows, unique_by: [:target_type, :target_key, :action])`:
/// an existing suggestion keeps its state and takes the subscription.
pub async fn upsert_all(pool: &PgPool, suggestions: &[NewSuggestion]) -> AppResult<()> {
    if suggestions.is_empty() {
        return Ok(());
    }
    let mut builder = sqlx::QueryBuilder::new(
        "INSERT INTO moderation_suggestions \
         (target_type, target_key, action, moderation_subscription_id, created_at, updated_at) ",
    );
    builder.push_values(suggestions, |mut row, suggestion| {
        row.push_bind(target_type_value(suggestion.target_type))
            .push_bind(&suggestion.target_key)
            .push_bind(action_value(suggestion.action))
            .push_bind(suggestion.moderation_subscription_id)
            .push("(now() AT TIME ZONE 'UTC')")
            .push("(now() AT TIME ZONE 'UTC')");
    });
    builder.push(
        " ON CONFLICT (target_type, target_key, action) DO UPDATE SET \
         moderation_subscription_id = excluded.moderation_subscription_id, \
         updated_at = (CASE WHEN (moderation_suggestions.moderation_subscription_id IS NOT DISTINCT FROM excluded.moderation_subscription_id) \
                       THEN moderation_suggestions.updated_at ELSE excluded.updated_at END)",
    );
    builder.build().execute(pool).await?;
    Ok(())
}

/// `subscription.suggestions.where(target_type:, action:).where.not(target_key: keep)
/// .update_all(moderation_subscription_id: nil)`.
pub async fn orphan_others(
    pool: &PgPool,
    subscription_id: i64,
    target_type: &str,
    action: &str,
    keep: &[String],
) -> AppResult<()> {
    sqlx::query(
        "UPDATE moderation_suggestions SET moderation_subscription_id = NULL \
         WHERE moderation_subscription_id = $1 AND target_type = $2 AND action = $3 \
           AND NOT (target_key = ANY($4))",
    )
    .bind(subscription_id)
    .bind(target_type_value(target_type))
    .bind(action_value(action))
    .bind(keep)
    .execute(pool)
    .await?;
    Ok(())
}

/// `ModerationSuggestion.where(moderation_subscription_id: nil).delete_all`.
pub async fn delete_orphans(pool: &PgPool) -> AppResult<()> {
    sqlx::query("DELETE FROM moderation_suggestions WHERE moderation_subscription_id IS NULL")
        .execute(pool)
        .await?;
    Ok(())
}

/// `ModerationSuggestion.exists?(state: :new)`.
pub async fn any_new(pool: &PgPool) -> AppResult<bool> {
    Ok(sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM moderation_suggestions WHERE state = 0)",
    )
    .fetch_one(pool)
    .await?)
}

/// `ModerationSuggestion.where(state: :new).in_batches.update_all(state: :mailed)`.
pub async fn mark_new_as_mailed(pool: &PgPool) -> AppResult<()> {
    sqlx::query("UPDATE moderation_suggestions SET state = 1 WHERE state = 0")
        .execute(pool)
        .await?;
    Ok(())
}
