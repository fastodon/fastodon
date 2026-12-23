use chrono::NaiveDateTime;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};
use crate::models::account::{self, CounterKey};
use crate::models::concerns::relationship_cacheable;

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Follow {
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

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FollowAttributes {
    pub show_reblogs: Option<bool>,
    pub notify: Option<bool>,
    pub languages: Option<Vec<String>>,
    pub uri: Option<String>,
    pub rate_limit: bool,
    pub bypass_follow_limit: bool,
}

impl FollowAttributes {
    pub fn creation_show_reblogs(&self) -> bool {
        self.show_reblogs.unwrap_or(true)
    }

    pub fn creation_notify(&self) -> bool {
        self.notify.unwrap_or(false)
    }
}

pub fn is_local() -> bool {
    false
}

pub fn generate_uri_for(root_url: &str, uuid: &str) -> String {
    format!("{root_url}{uuid}")
}

pub fn languages_valid(languages: Option<&[String]>) -> bool {
    match languages {
        None => true,
        Some(list) => list
            .iter()
            .all(|code| crate::app::helpers::languages_helper::valid_locale(Some(code))),
    }
}

pub const MODEL_NAME: &str = "follow";

impl Follow {
    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Follow> {
        sqlx::query_as::<_, Follow>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM follows WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn find_by_pair(
        pool: &PgPool,
        account_id: i64,
        target_account_id: i64,
    ) -> AppResult<Option<Follow>> {
        Ok(sqlx::query_as::<_, Follow>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM follows WHERE account_id = $1 AND target_account_id = $2"
        )))
        .bind(account_id)
        .bind(target_account_id)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn update_uri(&mut self, pool: &PgPool, uri: Option<&str>) -> AppResult<()> {
        let row = sqlx::query_as::<_, Follow>(sqlx::AssertSqlSafe(format!(
            "UPDATE follows SET uri = $2, updated_at = (now() AT TIME ZONE 'UTC') \
             WHERE id = $1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(uri)
        .fetch_one(pool)
        .await?;
        *self = row;
        Ok(())
    }

    pub async fn recent_for_account(pool: &PgPool, account_id: i64) -> AppResult<Vec<Follow>> {
        Ok(sqlx::query_as::<_, Follow>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM follows WHERE account_id = $1 ORDER BY id DESC"
        )))
        .bind(account_id)
        .fetch_all(pool)
        .await?)
    }

    pub async fn destroy(&self, pool: &PgPool, redis: &mut ConnectionManager) -> AppResult<()> {
        if let Some(notification) =
            crate::models::notification::NotificationRow::find_by_activity(pool, "Follow", self.id)
                .await?
        {
            notification.destroy(pool).await?;
        }

        let deleted = sqlx::query("DELETE FROM follows WHERE id = $1")
            .bind(self.id)
            .execute(pool)
            .await?
            .rows_affected();
        if deleted == 0 {
            tracing::debug!(follow = self.id, "destroy found no row");
        }

        sqlx::query("DELETE FROM account_pins WHERE target_account_id = $1 AND account_id = $2")
            .bind(self.target_account_id)
            .bind(self.account_id)
            .execute(pool)
            .await?;

        account::decrement_count(pool, redis, self.account_id, CounterKey::FollowingCount).await?;
        account::decrement_count(
            pool,
            redis,
            self.target_account_id,
            CounterKey::FollowersCount,
        )
        .await?;

        self.run_commit_callbacks(pool, redis).await
    }

    pub async fn run_commit_callbacks(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
    ) -> AppResult<()> {
        relationship_cacheable::remove_relationship_cache(
            redis,
            self.account_id,
            self.target_account_id,
        )
        .await?;
        relationship_cacheable::invalidate_follow_recommendations_cache(redis, self.account_id)
            .await?;
        self.invalidate_hash_cache(pool, redis).await
    }

    async fn invalidate_hash_cache(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
    ) -> AppResult<()> {
        let follower = account::find(pool, self.account_id).await?;
        let target = account::find(pool, self.target_account_id).await?;
        if follower.is_local() && target.is_local() {
            return Ok(());
        }
        let prefix = follower.synchronization_uri_prefix();
        crate::config::cache::delete(
            redis,
            &format!("followers_hash:{}:{prefix}", self.target_account_id),
        )
        .await
    }

    pub async fn revoke_request(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
    ) -> AppResult<crate::models::follow_request::FollowRequest> {
        let request = crate::models::follow_request::FollowRequest::create(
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
                bypass_follow_limit: false,
            },
            None,
        )
        .await?;
        self.destroy(pool, redis).await?;
        Ok(request)
    }
}

pub async fn follow(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    account_id: i64,
    target_account_id: i64,
    attributes: &FollowAttributes,
    root_url: Option<&str>,
) -> AppResult<Follow> {
    let existing = Follow::find_by_pair(pool, account_id, target_account_id).await?;

    let mut record = match existing {
        Some(record) => record,
        None => {
            create(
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
        if !languages_valid(record.languages.as_deref()) {
            return Err(crate::app::lib::validation_error_formatter::validation(&[
                crate::app::lib::validation_error_formatter::Entry::new(
                    MODEL_NAME,
                    "languages",
                    "invalid",
                ),
            ]));
        }
        sqlx::query(
            "UPDATE follows SET show_reblogs = $2, notify = $3, languages = $4, \
             updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1",
        )
        .bind(record.id)
        .bind(record.show_reblogs)
        .bind(record.notify)
        .bind(record.languages.as_deref())
        .execute(pool)
        .await?;
        record.run_commit_callbacks(pool, redis).await?;
    }

    Ok(record)
}

async fn create(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    account_id: i64,
    target_account_id: i64,
    attributes: &FollowAttributes,
    root_url: Option<&str>,
) -> AppResult<Follow> {
    let follower = account::find(pool, account_id).await?;
    if !attributes.bypass_follow_limit {
        let stat = account::account_stat(pool, account_id).await?;
        let (limit, ratio) = follow_limit_settings();
        if crate::validators::follow_limit::is_rejected(
            Some(follower.is_local()),
            stat.following_count,
            stat.followers_count,
            limit,
            ratio,
        ) {
            return Err(crate::app::lib::validation_error_formatter::validation(&[
                follow_limit_entry(
                    MODEL_NAME,
                    stat.following_count,
                    stat.followers_count,
                    limit,
                    ratio,
                ),
            ]));
        }
    }

    if !languages_valid(attributes.languages.as_deref()) {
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
        None => root_url.map(|root| generate_uri_for(root, &crate::vendor::secure_random::uuid())),
    };

    let record = sqlx::query_as::<_, Follow>(sqlx::AssertSqlSafe(format!(
        "INSERT INTO follows (account_id, target_account_id, show_reblogs, notify, languages, \
         uri, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, $5, $6, (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC')) \
         RETURNING {COLUMNS}"
    )))
    .bind(account_id)
    .bind(target_account_id)
    .bind(attributes.creation_show_reblogs())
    .bind(attributes.creation_notify())
    .bind(attributes.languages.as_deref())
    .bind(uri)
    .fetch_one(pool)
    .await
    .map_err(unique_violation_to_validation)?;

    account::increment_count(pool, redis, account_id, CounterKey::FollowingCount, None).await?;
    account::increment_count(
        pool,
        redis,
        target_account_id,
        CounterKey::FollowersCount,
        None,
    )
    .await?;

    record_rate_limit(
        redis,
        account_id,
        follower.is_local(),
        attributes.rate_limit,
        chrono::Utc::now().timestamp(),
    )
    .await
    .map_err(|error| match error {
        crate::app::lib::rate_limiter::Error::RateLimitExceeded => AppError::RateLimitExceeded,
        crate::app::lib::rate_limiter::Error::Redis(error) => AppError::Redis(error),
    })?;

    record.run_commit_callbacks(pool, redis).await?;
    Ok(record)
}

pub(crate) fn follow_limit_entry(
    model: &str,
    following_count: i64,
    followers_count: i64,
    limit: i64,
    ratio: f64,
) -> crate::app::lib::validation_error_formatter::Entry {
    crate::app::lib::validation_error_formatter::Entry::base_message(
        model,
        "users.follow_limit_reached",
    )
    .with(
        "limit",
        crate::validators::follow_limit::limit_for_account(
            following_count,
            followers_count,
            limit,
            ratio,
        )
        .to_string(),
    )
}

pub(crate) fn follow_limit_settings() -> (i64, f64) {
    let env = crate::config::env::process();
    let limit = match crate::config::env::get(env, "MAX_FOLLOWS_THRESHOLD") {
        Some(raw) => crate::vendor::ruby_coerce::to_i(raw),
        None => crate::validators::follow_limit::DEFAULT_LIMIT,
    };
    let ratio = match crate::config::env::get(env, "MAX_FOLLOWS_RATIO") {
        Some(raw) => crate::vendor::ruby_coerce::to_f(raw),
        None => crate::validators::follow_limit::DEFAULT_RATIO,
    };
    (limit, ratio)
}

pub async fn record_rate_limit(
    redis: &mut ConnectionManager,
    account_id: i64,
    account_is_local: bool,
    rate_limit: bool,
    now_epoch: i64,
) -> Result<bool, crate::app::lib::rate_limiter::Error> {
    if !(rate_limit && account_is_local) {
        return Ok(false);
    }
    crate::app::lib::rate_limiter::RateLimiter::new(
        account_id,
        crate::app::lib::rate_limiter::Family::Follows,
        now_epoch,
    )
    .record(redis, now_epoch)
    .await?;
    Ok(true)
}

fn unique_violation_to_validation(error: sqlx::Error) -> AppError {
    if crate::error::is_unique_violation(&error) {
        return crate::app::lib::validation_error_formatter::validation(&[
            crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "account_id",
                "taken",
            ),
        ]);
    }
    AppError::Db(error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generate_uri_for_drops_the_payloads_segment() {
        assert_eq!(
            generate_uri_for("https://example.com/", "abc"),
            "https://example.com/abc"
        );
        assert_eq!(
            generate_uri_for("https://example.com/prefix/", "abc"),
            "https://example.com/prefix/abc"
        );
        assert!(!generate_uri_for("https://example.com/", "abc").contains("payloads"));
    }

    #[test]
    fn the_creation_defaults_are_asymmetric() {
        let attributes = FollowAttributes::default();
        assert!(attributes.creation_show_reblogs());
        assert!(!attributes.creation_notify());

        let explicit = FollowAttributes {
            show_reblogs: Some(false),
            notify: Some(true),
            ..FollowAttributes::default()
        };
        assert!(!explicit.creation_show_reblogs());
        assert!(explicit.creation_notify());
    }

    #[test]
    fn language_validation_accepts_nil_and_empty() {
        assert!(languages_valid(None));
        assert!(languages_valid(Some(&[])));
        assert!(languages_valid(Some(&["en".to_owned()])));
        assert!(!languages_valid(Some(&["en".to_owned(), "zz".to_owned()])));
    }

    #[test]
    fn a_follow_is_never_local() {
        assert!(!is_local());
    }
}
