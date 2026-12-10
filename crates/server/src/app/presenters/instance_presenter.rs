use crate::vendor::ruby_string::is_blank;
use chrono::{DateTime, Duration, Utc};
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::lib::activity_tracker::{ActivityTracker, Kind};
use crate::app::lib::tag_manager::TagManager;
use crate::config::cache;
use crate::config::env::Env;
use crate::error::AppResult;
use crate::models::account::AccountRow;
use crate::models::rule::{Rule, RuleTranslation};
use crate::models::site_upload::SiteUpload;

pub use crate::app::services::activitypub_context::Settings;

pub const DEFAULT_ACTIVE_WEEKS: i64 = 4;

pub fn domain(hosts: &crate::config::Hosts) -> String {
    hosts.local_domain.clone()
}

pub fn languages(env: &Env) -> Vec<&'static str> {
    vec![crate::config::i18n::default_locale(env)]
}

pub fn version(env: &Env) -> String {
    crate::support::version::to_s_from_env(env)
}

pub fn source_url(env: &Env) -> String {
    crate::support::version::source_url_from_env(env)
}

pub async fn title(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    settings: &Settings,
) -> AppResult<String> {
    settings.read_string(pool, redis, "site_title").await
}

pub async fn description(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    settings: &Settings,
) -> AppResult<String> {
    settings
        .read_string(pool, redis, "site_short_description")
        .await
}

pub async fn extended_description(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    settings: &Settings,
) -> AppResult<String> {
    settings
        .read_string(pool, redis, "site_extended_description")
        .await
}

pub async fn status_page_url(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    settings: &Settings,
) -> AppResult<String> {
    settings.read_string(pool, redis, "status_page_url").await
}

pub async fn contact_email(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    settings: &Settings,
) -> AppResult<String> {
    settings
        .read_string(pool, redis, "site_contact_email")
        .await
}

pub fn split_contact_username(value: &str) -> Option<(&str, Option<&str>)> {
    let stripped = crate::vendor::ruby_string::strip(value);
    let stripped = stripped.strip_prefix('@').unwrap_or(stripped);
    if stripped.is_empty() {
        return None;
    }
    let (username, domain) = match stripped.split_once('@') {
        Some((username, domain)) => (username, Some(domain)),
        None => (stripped, None),
    };
    if is_blank(username) {
        None
    } else {
        Some((username, domain))
    }
}

pub async fn contact_account(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    settings: &Settings,
    tag_manager: &TagManager,
) -> AppResult<Option<AccountRow>> {
    let raw = settings
        .read_string(pool, redis, "site_contact_username")
        .await?;
    let Some((username, domain)) = split_contact_username(&raw) else {
        return Ok(None);
    };
    let domain = domain.filter(|domain| !tag_manager.local_domain(Some(domain)));
    crate::models::account::find_remote(pool, username, domain).await
}

pub async fn rules(pool: &PgPool) -> AppResult<Vec<(Rule, Vec<RuleTranslation>)>> {
    let mut out = Vec::new();
    for rule in Rule::ordered(pool).await? {
        let translations = rule.translations(pool).await?;
        out.push((rule, translations));
    }
    Ok(out)
}

pub async fn thumbnail(
    pool: &PgPool,
    redis: &mut ConnectionManager,
) -> AppResult<Option<SiteUpload>> {
    SiteUpload::cached_by_var(pool, redis, "thumbnail").await
}

pub async fn mascot(pool: &PgPool, redis: &mut ConnectionManager) -> AppResult<Option<SiteUpload>> {
    SiteUpload::cached_by_var(pool, redis, "mascot").await
}

pub async fn favicon(
    pool: &PgPool,
    redis: &mut ConnectionManager,
) -> AppResult<Option<SiteUpload>> {
    SiteUpload::cached_by_var(pool, redis, "favicon").await
}

pub async fn app_icon(
    pool: &PgPool,
    redis: &mut ConnectionManager,
) -> AppResult<Option<SiteUpload>> {
    SiteUpload::cached_by_var(pool, redis, "app_icon").await
}

pub fn active_user_count_key(num_weeks: i64) -> String {
    format!("active_user_count/{num_weeks}")
}

pub async fn user_count(pool: &PgPool, redis: &mut ConnectionManager) -> AppResult<i64> {
    let cached = cache::fetch(redis, "user_count", || async {
        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM users \
             INNER JOIN accounts ON accounts.id = users.account_id \
             WHERE users.confirmed_at IS NOT NULL AND accounts.suspended_at IS NULL AND accounts.requested_deletion_at IS NULL",
        )
        .fetch_one(pool)
        .await?;
        Ok(serde_json::json!(count))
    })
    .await?;
    Ok(cached.as_i64().unwrap_or_default())
}

pub async fn active_user_count(
    redis: &mut ConnectionManager,
    num_weeks: i64,
    now: DateTime<Utc>,
) -> AppResult<i64> {
    let key = active_user_count_key(num_weeks);
    let start_at = now - Duration::weeks(num_weeks);
    let mut tracker_redis = redis.clone();
    let cached = cache::fetch(redis, &key, || async move {
        let total = ActivityTracker::new("activity:logins", Kind::Unique)
            .sum(&mut tracker_redis, start_at, now)
            .await?;
        Ok(serde_json::json!(total))
    })
    .await?;
    Ok(cached.as_i64().unwrap_or_default())
}

pub async fn status_count(pool: &PgPool, redis: &mut ConnectionManager) -> AppResult<i64> {
    let cached = cache::fetch(redis, "local_status_count", || async {
        let total: Option<i64> = sqlx::query_scalar(
            "SELECT SUM(account_stats.statuses_count)::bigint FROM accounts \
             INNER JOIN account_stats ON account_stats.account_id = accounts.id \
             WHERE accounts.domain IS NULL",
        )
        .fetch_one(pool)
        .await?;
        Ok(serde_json::json!(total))
    })
    .await?;
    Ok(cached.as_i64().unwrap_or_default())
}

pub async fn domain_count(pool: &PgPool, redis: &mut ConnectionManager) -> AppResult<i64> {
    let cached = cache::fetch(redis, "distinct_domain_count", || async {
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM instances")
            .fetch_one(pool)
            .await?;
        Ok(serde_json::json!(count))
    })
    .await?;
    Ok(cached.as_i64().unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_active_user_cache_key_is_scoped_by_week_count() {
        assert_eq!(active_user_count_key(4), "active_user_count/4");
        assert_eq!(active_user_count_key(24), "active_user_count/24");
        assert_eq!(DEFAULT_ACTIVE_WEEKS, 4);
    }

    #[test]
    fn the_contact_username_splits_the_way_ruby_does() {
        assert_eq!(
            split_contact_username(" @alice@example.com \n"),
            Some(("alice", Some("example.com")))
        );
        assert_eq!(split_contact_username("alice"), Some(("alice", None)));
        assert_eq!(split_contact_username("@alice"), Some(("alice", None)));
        assert_eq!(split_contact_username("alice@"), Some(("alice", Some(""))));
        assert_eq!(
            split_contact_username("alice@a@b"),
            Some(("alice", Some("a@b")))
        );
        assert_eq!(split_contact_username("@@alice"), None);
        assert_eq!(split_contact_username("   "), None);
        assert_eq!(split_contact_username(""), None);
        assert_eq!(split_contact_username("@"), None);
    }

    #[test]
    fn the_only_advertised_language_is_the_default_locale() {
        let env: Env = [("DEFAULT_LOCALE".to_owned(), "de".to_owned())]
            .into_iter()
            .collect();
        assert_eq!(languages(&env), vec!["de"]);
        assert_eq!(languages(&Env::new()), vec!["en"]);
    }
}
