use chrono::NaiveDateTime;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};
use crate::models::concerns::relationship_cacheable;

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Mute {
    pub id: i64,
    pub account_id: i64,
    pub target_account_id: i64,
    pub hide_notifications: bool,
    pub expires_at: Option<NaiveDateTime>,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

pub const COLUMNS: &str = "id, account_id, target_account_id, hide_notifications, expires_at, \
                           created_at, updated_at";

pub const MODEL_NAME: &str = "mute";

impl Mute {
    pub async fn find_by_pair(
        pool: &PgPool,
        account_id: i64,
        target_account_id: i64,
    ) -> AppResult<Option<Mute>> {
        Ok(sqlx::query_as::<_, Mute>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM mutes WHERE account_id = $1 AND target_account_id = $2"
        )))
        .bind(account_id)
        .bind(target_account_id)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn mute(
        pool: &PgPool,
        redis: &mut ConnectionManager,
        account_id: i64,
        target_account_id: i64,
        notifications: Option<bool>,
        duration_seconds: i64,
    ) -> AppResult<Mute> {
        let notifications = notifications.unwrap_or(true);
        let expires_in = (duration_seconds != 0).then_some(duration_seconds);

        let existing = Mute::find_by_pair(pool, account_id, target_account_id).await?;

        let record = match existing {
            None => {
                let record = sqlx::query_as::<_, Mute>(sqlx::AssertSqlSafe(format!(
                    "INSERT INTO mutes (account_id, target_account_id, hide_notifications, \
                     expires_at, created_at, updated_at) \
                     VALUES ($1, $2, $3, \
                       CASE WHEN $4::bigint IS NULL THEN NULL \
                            ELSE (now() AT TIME ZONE 'UTC') + make_interval(secs => $4::bigint) \
                       END, \
                       (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC')) \
                     RETURNING {COLUMNS}"
                )))
                .bind(account_id)
                .bind(target_account_id)
                .bind(notifications)
                .bind(expires_in)
                .fetch_one(pool)
                .await
                .map_err(|error| match &error {
                    error if crate::error::is_unique_violation(error) => {
                        crate::app::lib::validation_error_formatter::validation(&[
                            crate::app::lib::validation_error_formatter::Entry::new(
                                MODEL_NAME,
                                "account_id",
                                "taken",
                            ),
                        ])
                    }
                    _ => AppError::Db(error),
                })?;
                record.run_commit_callbacks(redis).await?;
                record
            }
            Some(found) => {
                let expires_at_changed = expires_in.is_some() || found.expires_at.is_some();
                let mut record = if expires_at_changed {
                    sqlx::query_as::<_, Mute>(sqlx::AssertSqlSafe(format!(
                        "UPDATE mutes SET expires_at = \
                           CASE WHEN $2::bigint IS NULL THEN NULL \
                                ELSE (now() AT TIME ZONE 'UTC') \
                                     + make_interval(secs => $2::bigint) \
                           END, \
                         updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1 RETURNING {COLUMNS}"
                    )))
                    .bind(found.id)
                    .bind(expires_in)
                    .fetch_one(pool)
                    .await?
                } else {
                    found
                };
                record.run_commit_callbacks(redis).await?;

                if record.hide_notifications != notifications {
                    record = sqlx::query_as::<_, Mute>(sqlx::AssertSqlSafe(format!(
                        "UPDATE mutes SET hide_notifications = $2, \
                         updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1 RETURNING {COLUMNS}"
                    )))
                    .bind(record.id)
                    .bind(notifications)
                    .fetch_one(pool)
                    .await?;
                    record.run_commit_callbacks(redis).await?;
                }
                record
            }
        };

        Ok(record)
    }

    pub async fn destroy(&self, pool: &PgPool, redis: &mut ConnectionManager) -> AppResult<()> {
        sqlx::query("DELETE FROM mutes WHERE id = $1")
            .bind(self.id)
            .execute(pool)
            .await?;
        self.run_commit_callbacks(redis).await
    }

    pub async fn run_commit_callbacks(&self, redis: &mut ConnectionManager) -> AppResult<()> {
        relationship_cacheable::remove_relationship_cache(
            redis,
            self.account_id,
            self.target_account_id,
        )
        .await?;
        relationship_cacheable::invalidate_blocking_cache(redis, &[self.account_id]).await?;
        relationship_cacheable::invalidate_follow_recommendations_cache(redis, self.account_id)
            .await
    }

    pub fn expired(&self, now: f64) -> bool {
        crate::models::expireable::expired(
            self.expires_at.map(|at| at.and_utc().timestamp() as f64),
            now,
        )
    }
}

pub mod conversation {
    use super::*;

    #[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
    pub struct ConversationMute {
        pub id: i64,
        pub account_id: i64,
        pub conversation_id: i64,
    }

    pub async fn mute_conversation(
        pool: &PgPool,
        account_id: i64,
        conversation_id: i64,
    ) -> AppResult<ConversationMute> {
        if let Some(existing) = sqlx::query_as::<_, ConversationMute>(
            "SELECT id, account_id, conversation_id FROM conversation_mutes \
             WHERE account_id = $1 AND conversation_id = $2",
        )
        .bind(account_id)
        .bind(conversation_id)
        .fetch_optional(pool)
        .await?
        {
            return Ok(existing);
        }

        Ok(sqlx::query_as::<_, ConversationMute>(
            "INSERT INTO conversation_mutes (account_id, conversation_id) VALUES ($1, $2) \
             RETURNING id, account_id, conversation_id",
        )
        .bind(account_id)
        .bind(conversation_id)
        .fetch_one(pool)
        .await?)
    }

    pub async fn unmute_conversation(
        pool: &PgPool,
        account_id: i64,
        conversation_id: i64,
    ) -> AppResult<bool> {
        let deleted = sqlx::query(
            "DELETE FROM conversation_mutes WHERE account_id = $1 AND conversation_id = $2",
        )
        .bind(account_id)
        .bind(conversation_id)
        .execute(pool)
        .await?
        .rows_affected();
        Ok(deleted > 0)
    }

    pub async fn muting_conversation(
        pool: &PgPool,
        account_id: i64,
        conversation_id: i64,
    ) -> AppResult<bool> {
        Ok(sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM conversation_mutes WHERE account_id = $1 \
             AND conversation_id = $2)",
        )
        .bind(account_id)
        .bind(conversation_id)
        .fetch_one(pool)
        .await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn a_mute_with_no_expiry_never_expires() {
        let mute = Mute {
            id: 1,
            account_id: 1,
            target_account_id: 2,
            hide_notifications: true,
            expires_at: None,
            created_at: chrono::Utc.timestamp_opt(0, 0).unwrap().naive_utc(),
            updated_at: chrono::Utc.timestamp_opt(0, 0).unwrap().naive_utc(),
        };
        assert!(!mute.expired(1e12));
    }

    #[test]
    fn expiry_is_strict() {
        let at = chrono::Utc.timestamp_opt(1_000, 0).unwrap().naive_utc();
        let mute = Mute {
            id: 1,
            account_id: 1,
            target_account_id: 2,
            hide_notifications: true,
            expires_at: Some(at),
            created_at: at,
            updated_at: at,
        };
        assert!(!mute.expired(1_000.0));
        assert!(mute.expired(1_000.5));
    }
}
