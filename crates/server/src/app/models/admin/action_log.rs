use chrono::NaiveDateTime;
use sqlx::PgPool;

use crate::error::AppResult;

pub const COLUMNS: &str = "id, account_id, action, created_at, human_identifier, permalink, \
                           recorded_changes, recorded_changes_format, route_param, target_id, \
                           target_type, updated_at, moderation_subscription_id";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct ActionLog {
    pub id: i64,
    pub account_id: i64,
    pub action: String,
    pub created_at: NaiveDateTime,
    pub human_identifier: Option<String>,
    pub permalink: Option<String>,
    pub recorded_changes: Option<serde_json::Value>,
    pub recorded_changes_format: Option<String>,
    pub route_param: Option<String>,
    pub target_id: Option<i64>,
    pub target_type: Option<String>,
    pub updated_at: NaiveDateTime,
    /// Set when the action was suggested by a moderation subscription.
    pub moderation_subscription_id: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LogTarget {
    pub target_type: Option<String>,
    pub target_id: Option<i64>,
    pub human_identifier: Option<String>,
    pub route_param: Option<String>,
    pub permalink: Option<String>,
}

impl LogTarget {
    /// A target that has no route parameter or permalink.
    pub fn new(target_type: &str, target_id: i64, human_identifier: impl Into<String>) -> Self {
        Self {
            target_type: Some(target_type.to_owned()),
            target_id: Some(target_id),
            human_identifier: Some(human_identifier.into()),
            ..Self::default()
        }
    }

    /// A `User` target, routed by its account.
    pub fn user(user_id: i64, human_identifier: impl Into<String>, account_id: i64) -> Self {
        Self {
            route_param: Some(account_id.to_string()),
            ..Self::new("User", user_id, human_identifier)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewActionLog {
    pub account_id: i64,
    pub action: String,
    pub target: LogTarget,
}

impl ActionLog {
    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        crate::models::application_record::find(pool, "admin_action_logs", COLUMNS, id).await
    }

    pub async fn latest(pool: &PgPool) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM admin_action_logs ORDER BY id DESC"
        )))
        .fetch_all(pool)
        .await?)
    }

    /// A page of `Admin::ActionLog.latest.where.not(moderation_subscription_id: nil)`'s ids,
    /// and their total.
    pub async fn moderation_subscription_page(
        pool: &PgPool,
        limit: i64,
        offset: i64,
    ) -> AppResult<(Vec<i64>, i64)> {
        let ids = sqlx::query_scalar::<_, i64>(
            "SELECT id FROM admin_action_logs WHERE moderation_subscription_id IS NOT NULL \
             ORDER BY id DESC LIMIT $1 OFFSET $2",
        )
        .bind(limit)
        .bind(offset)
        .fetch_all(pool)
        .await?;
        let total = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM admin_action_logs WHERE moderation_subscription_id IS NOT NULL",
        )
        .fetch_one(pool)
        .await?;
        Ok((ids, total))
    }

    pub async fn by_ids(pool: &PgPool, ids: &[i64]) -> AppResult<Vec<Self>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let rows = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM admin_action_logs WHERE id = ANY($1)"
        )))
        .bind(ids)
        .fetch_all(pool)
        .await?;
        Ok(ids
            .iter()
            .filter_map(|id| rows.iter().find(|row| row.id == *id).cloned())
            .collect())
    }

    pub async fn create(pool: &PgPool, new: NewActionLog) -> AppResult<Self> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO admin_action_logs \
             (account_id, action, target_type, target_id, human_identifier, route_param, \
              permalink, created_at, updated_at) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,(now() AT TIME ZONE 'UTC'),(now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
        )))
        .bind(new.account_id)
        .bind(&new.action)
        .bind(new.target.target_type.as_deref())
        .bind(new.target.target_id)
        .bind(new.target.human_identifier.as_deref())
        .bind(new.target.route_param.as_deref())
        .bind(new.target.permalink.as_deref())
        .fetch_one(pool)
        .await?)
    }

    /// `create!(..., moderation_subscription_id:)`: an action a moderation subscription
    /// suggested or applied.
    pub async fn create_attributed(
        pool: &PgPool,
        new: NewActionLog,
        moderation_subscription_id: Option<i64>,
    ) -> AppResult<Self> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO admin_action_logs \
             (account_id, action, target_type, target_id, human_identifier, route_param, \
              permalink, moderation_subscription_id, created_at, updated_at) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,(now() AT TIME ZONE 'UTC'),(now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
        )))
        .bind(new.account_id)
        .bind(&new.action)
        .bind(new.target.target_type.as_deref())
        .bind(new.target.target_id)
        .bind(new.target.human_identifier.as_deref())
        .bind(new.target.route_param.as_deref())
        .bind(new.target.permalink.as_deref())
        .bind(moderation_subscription_id)
        .fetch_one(pool)
        .await?)
    }

    pub async fn create_with_changes(
        pool: &PgPool,
        new: NewActionLog,
        recorded_changes: serde_json::Value,
        recorded_changes_format: &str,
    ) -> AppResult<Self> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO admin_action_logs \
             (account_id, action, target_type, target_id, human_identifier, route_param, \
              permalink, recorded_changes, recorded_changes_format, created_at, updated_at) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,(now() AT TIME ZONE 'UTC'), \
                     (now() AT TIME ZONE 'UTC')) RETURNING {COLUMNS}"
        )))
        .bind(new.account_id)
        .bind(&new.action)
        .bind(new.target.target_type.as_deref())
        .bind(new.target.target_id)
        .bind(new.target.human_identifier.as_deref())
        .bind(new.target.route_param.as_deref())
        .bind(new.target.permalink.as_deref())
        .bind(recorded_changes)
        .bind(recorded_changes_format)
        .fetch_one(pool)
        .await?)
    }
}
