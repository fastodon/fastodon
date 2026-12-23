use chrono::NaiveDateTime;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};
use crate::models::concerns::relationship_cacheable;
use crate::models::follow::{self, Follow, FollowAttributes};

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct FollowRequest {
    pub id: i64,
    pub account_id: i64,
    pub target_account_id: i64,
    pub show_reblogs: bool,
    pub notify: bool,
    pub languages: Option<Vec<String>>,
    pub uri: Option<String>,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

pub const COLUMNS: &str = "id, account_id, target_account_id, show_reblogs, notify, languages, \
                           uri, created_at, updated_at";

pub fn is_local() -> bool {
    false
}

pub const MODEL_NAME: &str = "follow_request";

impl FollowRequest {
    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Option<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM follow_requests WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn find_by_pair(
        pool: &PgPool,
        account_id: i64,
        target_account_id: i64,
    ) -> AppResult<Option<FollowRequest>> {
        Ok(
            sqlx::query_as::<_, FollowRequest>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM follow_requests WHERE account_id = $1 AND target_account_id = $2"
        )))
            .bind(account_id)
            .bind(target_account_id)
            .fetch_optional(pool)
            .await?,
        )
    }

    pub async fn exists_for_pair(
        pool: &PgPool,
        account_id: i64,
        target_account_id: i64,
    ) -> AppResult<bool> {
        Ok(sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM follow_requests WHERE account_id = $1 \
             AND target_account_id = $2)",
        )
        .bind(account_id)
        .bind(target_account_id)
        .fetch_one(pool)
        .await?)
    }

    pub async fn create(
        pool: &PgPool,
        redis: &mut ConnectionManager,
        account_id: i64,
        target_account_id: i64,
        attributes: &FollowAttributes,
        root_url: Option<&str>,
    ) -> AppResult<FollowRequest> {
        let requester = crate::models::account::find(pool, account_id).await?;
        if !attributes.bypass_follow_limit {
            let stat = crate::models::account::account_stat(pool, account_id).await?;
            let (limit, ratio) = follow::follow_limit_settings();
            if crate::validators::follow_limit::is_rejected(
                Some(requester.is_local()),
                stat.following_count,
                stat.followers_count,
                limit,
                ratio,
            ) {
                return Err(crate::app::lib::validation_error_formatter::validation(&[
                    follow::follow_limit_entry(
                        MODEL_NAME,
                        stat.following_count,
                        stat.followers_count,
                        limit,
                        ratio,
                    ),
                ]));
            }
        }

        if !follow::languages_valid(attributes.languages.as_deref()) {
            return Err(crate::app::lib::validation_error_formatter::validation(&[
                crate::app::lib::validation_error_formatter::Entry::new(
                    MODEL_NAME,
                    "languages",
                    "invalid",
                ),
            ]));
        }

        let uri = match &attributes.uri {
            Some(uri) => Some(uri.clone()),
            None => root_url
                .map(|root| follow::generate_uri_for(root, &crate::vendor::secure_random::uuid())),
        };

        let record = sqlx::query_as::<_, FollowRequest>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO follow_requests (account_id, target_account_id, show_reblogs, notify, \
             languages, uri, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $6, (now() AT TIME ZONE 'UTC'), \
             (now() AT TIME ZONE 'UTC')) RETURNING {COLUMNS}"
        )))
        .bind(account_id)
        .bind(target_account_id)
        .bind(attributes.creation_show_reblogs())
        .bind(attributes.creation_notify())
        .bind(attributes.languages.as_deref())
        .bind(uri)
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

        follow::record_rate_limit(
            redis,
            account_id,
            requester.is_local(),
            attributes.rate_limit,
            chrono::Utc::now().timestamp(),
        )
        .await
        .map_err(|error| match error {
            crate::app::lib::rate_limiter::Error::RateLimitExceeded => AppError::RateLimitExceeded,
            crate::app::lib::rate_limiter::Error::Redis(error) => AppError::Redis(error),
        })?;

        record.run_commit_callbacks(redis).await?;
        Ok(record)
    }

    pub async fn update_uri(&mut self, pool: &PgPool, uri: Option<&str>) -> AppResult<()> {
        let row = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE follow_requests SET uri = $2, updated_at = (now() AT TIME ZONE 'UTC') \
             WHERE id = $1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(uri)
        .fetch_one(pool)
        .await?;
        *self = row;
        Ok(())
    }

    pub async fn run_commit_callbacks(&self, redis: &mut ConnectionManager) -> AppResult<()> {
        relationship_cacheable::remove_relationship_cache(
            redis,
            self.account_id,
            self.target_account_id,
        )
        .await?;
        relationship_cacheable::invalidate_follow_recommendations_cache(redis, self.account_id)
            .await
    }

    pub async fn destroy(&self, pool: &PgPool, redis: &mut ConnectionManager) -> AppResult<()> {
        if let Some(notification) = crate::models::notification::NotificationRow::find_by_activity(
            pool,
            "FollowRequest",
            self.id,
        )
        .await?
        {
            notification.destroy(pool).await?;
        }

        sqlx::query("DELETE FROM follow_requests WHERE id = $1")
            .bind(self.id)
            .execute(pool)
            .await?;
        self.run_commit_callbacks(redis).await
    }

    pub async fn reject(&self, pool: &PgPool, redis: &mut ConnectionManager) -> AppResult<()> {
        self.destroy(pool, redis).await
    }

    pub async fn authorize(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        account_is_local: bool,
        root_url: Option<&str>,
    ) -> AppResult<(Follow, AuthorizeDeliveries)> {
        let follow = follow::follow(
            pool,
            redis,
            self.account_id,
            self.target_account_id,
            &FollowAttributes {
                show_reblogs: Some(self.show_reblogs),
                notify: Some(self.notify),
                languages: self.languages.clone(),
                uri: self.uri.clone(),
                rate_limit: false,
                bypass_follow_limit: true,
            },
            root_url,
        )
        .await?;

        let mut deliveries = AuthorizeDeliveries::default();

        if account_is_local {
            sqlx::query(
                "UPDATE list_accounts SET follow_request_id = NULL, follow_id = $2 \
                 WHERE follow_request_id = $1",
            )
            .bind(self.id)
            .bind(follow.id)
            .execute(pool)
            .await?;

            deliveries.merge_home = Some((self.target_account_id, self.account_id));

            deliveries.merge_lists = sqlx::query_scalar::<_, i64>(
                "SELECT lists.id FROM lists \
                 INNER JOIN list_accounts ON list_accounts.list_id = lists.id \
                 WHERE lists.account_id = $1 AND list_accounts.account_id = $2",
            )
            .bind(self.account_id)
            .bind(self.target_account_id)
            .fetch_all(pool)
            .await?;
        }

        self.destroy(pool, redis).await?;
        Ok((follow, deliveries))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AuthorizeDeliveries {
    pub merge_home: Option<(i64, i64)>,
    pub merge_lists: Vec<i64>,
}

pub async fn request_follow(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    account_id: i64,
    target_account_id: i64,
    attributes: &FollowAttributes,
    root_url: Option<&str>,
) -> AppResult<FollowRequest> {
    let existing = FollowRequest::find_by_pair(pool, account_id, target_account_id).await?;

    let mut record = match existing {
        Some(record) => record,
        None => {
            FollowRequest::create(
                pool,
                redis,
                account_id,
                target_account_id,
                attributes,
                root_url,
            )
            .await?
        }
    };

    let mut changed = false;
    if let Some(show_reblogs) = attributes.show_reblogs {
        changed |= record.show_reblogs != show_reblogs;
        record.show_reblogs = show_reblogs;
    }
    if let Some(notify) = attributes.notify {
        changed |= record.notify != notify;
        record.notify = notify;
    }
    if let Some(languages) = &attributes.languages {
        changed |= record.languages.as_deref() != Some(languages.as_slice());
        record.languages = Some(languages.clone());
    }

    if changed {
        if !follow::languages_valid(record.languages.as_deref()) {
            return Err(crate::app::lib::validation_error_formatter::validation(&[
                crate::app::lib::validation_error_formatter::Entry::new(
                    MODEL_NAME,
                    "languages",
                    "invalid",
                ),
            ]));
        }
        sqlx::query(
            "UPDATE follow_requests SET show_reblogs = $2, notify = $3, languages = $4, \
             updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1",
        )
        .bind(record.id)
        .bind(record.show_reblogs)
        .bind(record.notify)
        .bind(record.languages.as_deref())
        .execute(pool)
        .await?;
        record.run_commit_callbacks(redis).await?;
    }

    Ok(record)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_is_never_local() {
        assert!(!is_local());
    }

    #[test]
    fn deliveries_default_to_nothing() {
        let deliveries = AuthorizeDeliveries::default();
        assert_eq!(deliveries.merge_home, None);
        assert!(deliveries.merge_lists.is_empty());
    }
}
