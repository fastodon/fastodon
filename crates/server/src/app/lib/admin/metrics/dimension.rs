use std::path::PathBuf;
use tokio::process::Command;

use redis::aio::ConnectionManager;
use serde_json::{json, Value};
use sqlx::PgPool;

use super::{Labels, ParameterMissing, Params, Window, CACHE_TTL_SECONDS};
use crate::app::helpers::languages_helper::standard_locale_name;
use crate::error::AppResult;
use crate::vendor::number_helper::number_to_human_size_for_locale;

pub use crate::config::chewy::Elasticsearch;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Languages,
    Sources,
    Servers,
    SpaceUsage,
    SoftwareVersions,
    TagServers,
    TagLanguages,
    InstanceAccounts,
    InstanceLanguages,
}

pub const KEYS: [Key; 9] = [
    Key::Languages,
    Key::Sources,
    Key::Servers,
    Key::SpaceUsage,
    Key::SoftwareVersions,
    Key::TagServers,
    Key::TagLanguages,
    Key::InstanceAccounts,
    Key::InstanceLanguages,
];

impl Key {
    pub fn name(self) -> &'static str {
        match self {
            Self::Languages => "languages",
            Self::Sources => "sources",
            Self::Servers => "servers",
            Self::SpaceUsage => "space_usage",
            Self::SoftwareVersions => "software_versions",
            Self::TagServers => "tag_servers",
            Self::TagLanguages => "tag_languages",
            Self::InstanceAccounts => "instance_accounts",
            Self::InstanceLanguages => "instance_languages",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        KEYS.into_iter().find(|key| key.name() == name)
    }

    pub fn with_params(self) -> bool {
        matches!(
            self,
            Self::TagServers
                | Self::TagLanguages
                | Self::InstanceAccounts
                | Self::InstanceLanguages
        )
    }

    pub fn permitted_params(self) -> &'static [&'static str] {
        match self {
            Self::TagServers | Self::TagLanguages => &["id"],
            Self::InstanceAccounts | Self::InstanceLanguages => &["domain"],
            _ => &[],
        }
    }
}

pub fn search_engine_name(info: &Value) -> &'static str {
    if info
        .get("version")
        .and_then(|version| version.get("distribution"))
        .and_then(Value::as_str)
        == Some("opensearch")
    {
        "OpenSearch"
    } else {
        "Elasticsearch"
    }
}

#[derive(Debug, Clone)]
pub struct Config {
    pub local_domain: String,
    pub mastodon_version: String,
    pub vips_binary: PathBuf,
    pub ffprobe_binary: PathBuf,
    pub runtime_description: String,
    pub runtime_version: String,
    pub elasticsearch: Elasticsearch,
}

impl Config {
    pub fn resolve(env: &crate::config::Env, rails_env: crate::config::RailsEnv) -> Self {
        Self {
            local_domain: crate::config::Hosts::resolve(env, rails_env).local_domain,
            mastodon_version: crate::support::version::to_s_from_env(env),
            vips_binary: PathBuf::from(
                crate::config::env::get(env, "VIPS_BINARY").unwrap_or("vips"),
            ),
            ffprobe_binary: PathBuf::from(
                crate::config::env::get(env, "FFPROBE_BINARY").unwrap_or("ffprobe"),
            ),
            runtime_description: env!("MASTODON_RUSTC_DESCRIPTION").to_owned(),
            runtime_version: env!("MASTODON_RUSTC_VERSION").to_owned(),
            elasticsearch: Elasticsearch::resolve(env, rails_env),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Dimension {
    pub key: Key,
    pub window: Window,
    pub limit: Option<i64>,
    pub params: Params,
}

pub fn retrieve(
    keys: &[String],
    window: Window,
    limit: Option<i64>,
    params: &Params,
) -> Result<Vec<Dimension>, ParameterMissing> {
    let window = window.bounded_to_two_years();
    let mut dimensions = Vec::new();
    for name in keys {
        let Some(key) = Key::from_name(name) else {
            continue;
        };
        let dimension_params = if key.with_params() {
            params.require(name)?.permit(key.permitted_params())
        } else {
            Params::new()
        };
        dimensions.push(Dimension {
            key,
            window,
            limit,
            params: dimension_params,
        });
    }
    Ok(dimensions)
}

impl Dimension {
    pub fn cache_key(&self) -> String {
        format!(
            "metrics/dimension/{};{};{};{}",
            self.key.name(),
            self.window.cache_fragment(),
            self.limit
                .map(|limit| limit.to_string())
                .unwrap_or_default(),
            self.params.canonicalized()
        )
    }

    pub async fn load(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        config: &Config,
        locale: &str,
    ) -> AppResult<Value> {
        crate::config::cache::fetch_with_expiry(redis, &self.cache_key(), CACHE_TTL_SECONDS, {
            let pool = pool.clone();
            let mut worker_redis = redis.clone();
            move || async move {
                self.perform_query(&pool, &mut worker_redis, config, locale)
                    .await
            }
        })
        .await
    }

    pub async fn perform_query(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        config: &Config,
        locale: &str,
    ) -> AppResult<Value> {
        let labels = Labels::for_locale(locale);
        match self.key {
            Key::Languages => {
                let rows: Vec<(Option<String>, i64)> = sqlx::query_as(
                    "SELECT locale, count(*) AS value FROM users \
                     WHERE current_sign_in_at BETWEEN $1 AND $2 AND locale IS NOT NULL \
                     GROUP BY locale ORDER BY count(*) DESC LIMIT $3",
                )
                .bind(self.window.start_at.naive_utc())
                .bind(self.window.end_at.naive_utc())
                .bind(self.limit)
                .fetch_all(pool)
                .await?;
                Ok(Value::Array(
                    rows.into_iter()
                        .map(|(key, value)| {
                            json!({
                                "key": key.clone(),
                                "human_key": standard_locale_name(key.as_deref(), labels.generic_none),
                                "value": value.to_string(),
                            })
                        })
                        .collect(),
                ))
            }
            Key::Sources => {
                let rows: Vec<(Option<String>, i64)> = sqlx::query_as(
                    "SELECT oauth_applications.name, count(*) AS value FROM users \
                     LEFT JOIN oauth_applications ON oauth_applications.id = users.created_by_application_id \
                     WHERE users.created_at BETWEEN $1 AND $2 \
                     GROUP BY oauth_applications.name ORDER BY count(*) DESC LIMIT $3",
                )
                .bind(self.window.start_at.naive_utc())
                .bind(self.window.end_at.naive_utc())
                .bind(self.limit)
                .fetch_all(pool)
                .await?;
                Ok(Value::Array(
                    rows.into_iter()
                        .map(|(name, value)| {
                            json!({
                                "key": name.clone().unwrap_or_else(|| "web".to_owned()),
                                "human_key": name.unwrap_or_else(|| labels.website.to_owned()),
                                "value": value.to_string(),
                            })
                        })
                        .collect(),
                ))
            }
            Key::Servers => {
                let rows: Vec<(Option<String>, i64)> = sqlx::query_as(
                    "SELECT accounts.domain, count(*) AS value FROM statuses \
                     INNER JOIN accounts ON accounts.id = statuses.account_id \
                     WHERE statuses.id BETWEEN $1 AND $2 \
                     GROUP BY accounts.domain ORDER BY count(*) DESC LIMIT $3",
                )
                .bind(self.window.earliest_status_id())
                .bind(self.window.latest_status_id())
                .bind(self.limit)
                .fetch_all(pool)
                .await?;
                Ok(domain_rows(rows, &config.local_domain))
            }
            Key::TagServers => {
                let rows: Vec<(Option<String>, i64)> = sqlx::query_as(
                    "SELECT accounts.domain, count(*) AS value FROM statuses \
                     INNER JOIN accounts ON accounts.id = statuses.account_id \
                     INNER JOIN statuses_tags ON statuses_tags.status_id = statuses.id \
                     WHERE statuses_tags.tag_id = $1 AND statuses.id BETWEEN $2 AND $3 \
                     GROUP BY accounts.domain ORDER BY count(*) DESC LIMIT $4",
                )
                .bind(self.tag_id())
                .bind(self.window.earliest_status_id())
                .bind(self.window.latest_status_id())
                .bind(self.limit)
                .fetch_all(pool)
                .await?;
                Ok(domain_rows(rows, &config.local_domain))
            }
            Key::TagLanguages => {
                let rows: Vec<(String, i64)> = sqlx::query_as(
                    "SELECT COALESCE(statuses.language, 'und') AS language, count(*) AS value \
                     FROM statuses \
                     INNER JOIN statuses_tags ON statuses_tags.status_id = statuses.id \
                     WHERE statuses_tags.tag_id = $1 AND statuses.id BETWEEN $2 AND $3 \
                     GROUP BY COALESCE(statuses.language, 'und') \
                     ORDER BY count(*) DESC LIMIT $4",
                )
                .bind(self.tag_id())
                .bind(self.window.earliest_status_id())
                .bind(self.window.latest_status_id())
                .bind(self.limit)
                .fetch_all(pool)
                .await?;
                Ok(language_rows(rows, labels.generic_none))
            }
            Key::InstanceLanguages => {
                let rows: Vec<(String, i64)> = sqlx::query_as(
                    "SELECT COALESCE(statuses.language, 'und') AS language, count(*) AS value \
                     FROM statuses \
                     INNER JOIN accounts ON accounts.id = statuses.account_id \
                     WHERE accounts.domain = $1 \
                       AND statuses.id BETWEEN $2 AND $3 \
                       AND statuses.reblog_of_id IS NULL \
                     GROUP BY COALESCE(statuses.language, 'und') \
                     ORDER BY count(*) DESC LIMIT $4",
                )
                .bind(self.params.text("domain").map(str::to_owned))
                .bind(self.window.earliest_status_id())
                .bind(self.window.latest_status_id())
                .bind(self.limit)
                .fetch_all(pool)
                .await?;
                Ok(language_rows(rows, labels.generic_none))
            }
            Key::InstanceAccounts => {
                let rows: Vec<(String, i64)> = sqlx::query_as(
                    "SELECT accounts.username, count(follows.*) AS value FROM accounts \
                     LEFT JOIN follows ON follows.target_account_id = accounts.id \
                     WHERE accounts.domain = $1 \
                     GROUP BY accounts.id, follows.target_account_id \
                     ORDER BY value DESC LIMIT $2",
                )
                .bind(self.params.text("domain").map(str::to_owned))
                .bind(self.limit)
                .fetch_all(pool)
                .await?;
                Ok(Value::Array(
                    rows.into_iter()
                        .map(|(username, value)| {
                            json!({
                                "key": username.clone(),
                                "human_key": username,
                                "value": value.to_string(),
                            })
                        })
                        .collect(),
                ))
            }
            Key::SpaceUsage => self.space_usage(pool, redis, config, locale, labels).await,
            Key::SoftwareVersions => self.software_versions(pool, redis, config).await,
        }
    }

    fn tag_id(&self) -> Option<i64> {
        self.params.text("id").and_then(|id| id.parse::<i64>().ok())
    }

    async fn space_usage(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        config: &Config,
        locale: &str,
        labels: Labels,
    ) -> AppResult<Value> {
        let postgresql: i64 = sqlx::query_scalar("SELECT pg_database_size(current_database())")
            .fetch_one(pool)
            .await?;
        let info = redis_info(redis).await?;
        let store = store_size(&info);
        let media = media_size(pool).await?;

        let mut rows = vec![
            space_row("postgresql", "PostgreSQL", postgresql, locale),
            space_row("redis", store_name(&info), store, locale),
            space_row("media", labels.media_storage, media, locale),
        ];
        if let (Some(search), Some(size)) = (
            config.elasticsearch.info().await,
            config.elasticsearch.store_size().await,
        ) {
            rows.push(space_row(
                "search",
                search_engine_name(&search),
                size,
                locale,
            ));
        }
        Ok(Value::Array(rows))
    }

    async fn software_versions(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        config: &Config,
    ) -> AppResult<Value> {
        let postgresql: String = sqlx::query_scalar("SELECT VERSION()")
            .fetch_one(pool)
            .await?;
        let postgresql = postgresql_version(&postgresql);
        let info = redis_info(redis).await?;
        let store_version = store_version(&info).unwrap_or_default();

        let mut rows = vec![
            version_row(
                "mastodon",
                "Mastodon",
                &config.mastodon_version,
                &config.mastodon_version,
            ),
            version_row(
                "rust",
                "Rust",
                &config.runtime_description,
                &config.runtime_version,
            ),
            version_row("postgresql", "PostgreSQL", &postgresql, &postgresql),
            version_row("redis", store_name(&info), &store_version, &store_version),
        ];
        if let Some(search) = config.elasticsearch.info().await {
            let version = search
                .get("version")
                .and_then(|version| version.get("number"))
                .and_then(Value::as_str)
                .unwrap_or_default();
            rows.push(version_row(
                "elasticsearch",
                search_engine_name(&search),
                version,
                version,
            ));
        }
        if let Some(version) = vips_version(&config.vips_binary).await {
            rows.push(version_row("libvips", "libvips", &version, &version));
        }
        if let Some(version) = ffmpeg_version(&config.ffprobe_binary).await {
            rows.push(version_row(
                "ffmpeg",
                "FFmpeg",
                &version,
                ffmpeg_release(&version),
            ));
        }
        Ok(Value::Array(rows))
    }
}

fn domain_rows(rows: Vec<(Option<String>, i64)>, local_domain: &str) -> Value {
    Value::Array(
        rows.into_iter()
            .map(|(domain, value)| {
                let key = domain.unwrap_or_else(|| local_domain.to_owned());
                json!({ "key": key.clone(), "human_key": key, "value": value.to_string() })
            })
            .collect(),
    )
}

fn language_rows(rows: Vec<(String, i64)>, generic_none: &str) -> Value {
    Value::Array(
        rows.into_iter()
            .map(|(language, value)| {
                json!({
                    "key": language.clone(),
                    "human_key": standard_locale_name(Some(&language), generic_none),
                    "value": value.to_string(),
                })
            })
            .collect(),
    )
}

fn space_row(key: &str, human_key: &str, value: i64, locale: &str) -> Value {
    json!({
        "key": key,
        "human_key": human_key,
        "value": value.to_string(),
        "unit": "bytes",
        "human_value": human_size(value, locale),
    })
}

fn version_row(key: &str, human_key: &str, value: &str, human_value: &str) -> Value {
    json!({
        "key": key,
        "human_key": human_key,
        "value": value,
        "human_value": human_value,
    })
}

pub fn human_size(value: i64, locale: &str) -> String {
    number_to_human_size_for_locale(value, locale)
        .or_else(|| number_to_human_size_for_locale(value, "en"))
        .unwrap_or_else(|| value.to_string())
}

async fn media_size(pool: &PgPool) -> AppResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT (\
           (SELECT COALESCE(SUM(COALESCE(file_file_size, 0) + COALESCE(thumbnail_file_size, 0)), 0) FROM media_attachments) \
         + (SELECT COALESCE(SUM(image_file_size), 0) FROM custom_emojis) \
         + (SELECT COALESCE(SUM(image_file_size), 0) FROM preview_cards) \
         + (SELECT COALESCE(SUM(COALESCE(avatar_file_size, 0) + COALESCE(header_file_size, 0)), 0) FROM accounts) \
         + (SELECT COALESCE(SUM(dump_file_size), 0) FROM backups) \
         + (SELECT COALESCE(SUM(file_file_size), 0) FROM site_uploads)\
         )::bigint",
    )
    .fetch_one(pool)
    .await?)
}

pub async fn redis_info(redis: &mut ConnectionManager) -> AppResult<String> {
    Ok(redis::cmd("INFO").query_async(redis).await?)
}

pub fn redis_info_value<'a>(info: &'a str, field: &str) -> Option<&'a str> {
    info.lines()
        .filter_map(|line| line.split_once(':'))
        .find(|(key, _)| *key == field)
        .map(|(_, value)| value.trim_end_matches('\r'))
}

pub fn store_name(info: &str) -> &'static str {
    if redis_info_value(info, "valkey_version").is_some() {
        "Valkey"
    } else if redis_info_value(info, "dragonfly_version").is_some() {
        "Dragonfly"
    } else {
        "Redis"
    }
}

pub fn store_version(info: &str) -> Option<String> {
    redis_info_value(info, "valkey_version")
        .or_else(|| redis_info_value(info, "dragonfly_version"))
        .or_else(|| redis_info_value(info, "redis_version"))
        .map(str::to_owned)
}

pub fn store_size(info: &str) -> i64 {
    redis_info_value(info, "used_memory")
        .and_then(|value| value.parse().ok())
        .unwrap_or_default()
}

pub fn postgresql_version(version: &str) -> String {
    version
        .strip_prefix("PostgreSQL ")
        .unwrap_or(version)
        .split_whitespace()
        .next()
        .unwrap_or(version)
        .to_owned()
}

async fn vips_version(binary: &std::path::Path) -> Option<String> {
    let output = Command::new(binary).arg("--version").output().await.ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?;
    let text = text.trim();
    Some(
        text.strip_prefix("vips-")
            .unwrap_or(text)
            .split_whitespace()
            .next()
            .unwrap_or(text)
            .to_owned(),
    )
}

async fn ffmpeg_version(binary: &std::path::Path) -> Option<String> {
    let output = Command::new(binary)
        .args(["-show_program_version", "-v", "0", "-of", "json"])
        .output()
        .await
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let document: Value = serde_json::from_slice(&output.stdout).ok()?;
    document
        .get("program_version")?
        .get("version")?
        .as_str()
        .map(str::to_owned)
}

/// FFmpeg's own release, shown without a packager's suffix: `7.1.5` of Debian's
/// `7.1.5-0+deb13u1`, which upstream shows whole and which is too wide for a phone. Any other
/// version, such as a git build's, is shown whole.
fn ffmpeg_release(version: &str) -> &str {
    let end = version
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(version.len());
    let release = &version[..end];
    let parts: Vec<&str> = release.split('.').collect();
    if parts.len() >= 2 && parts.iter().all(|part| !part.is_empty()) {
        release
    } else {
        version
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::lib::admin::metrics::ParamValue;
    use chrono::DateTime;

    fn window() -> Window {
        Window::new(
            DateTime::parse_from_rfc3339("2026-07-27T07:47:13Z").unwrap(),
            DateTime::parse_from_rfc3339("2026-07-30T07:47:13Z").unwrap(),
        )
    }

    #[test]
    fn the_registry_names_every_upstream_dimension() {
        let names: Vec<&str> = KEYS.iter().map(|key| key.name()).collect();
        assert_eq!(
            names,
            vec![
                "languages",
                "sources",
                "servers",
                "space_usage",
                "software_versions",
                "tag_servers",
                "tag_languages",
                "instance_accounts",
                "instance_languages",
            ]
        );
    }

    #[test]
    fn cache_keys_match_the_ruby_join() {
        let dimension = Dimension {
            key: Key::Languages,
            window: window(),
            limit: Some(5),
            params: Params::new(),
        };
        assert_eq!(
            dimension.cache_key(),
            "metrics/dimension/languages;2026-07-27T07:47:13+00:00;2026-07-30T07:47:13+00:00;5;"
        );

        let dimension = Dimension {
            key: Key::TagLanguages,
            window: window(),
            limit: None,
            params: Params::new().with_text("id", "7"),
        };
        assert_eq!(
            dimension.cache_key(),
            "metrics/dimension/tag_languages;2026-07-27T07:47:13+00:00;2026-07-30T07:47:13+00:00;;id=7"
        );
    }

    #[test]
    fn retrieve_requires_nested_params_only_for_parameterised_dimensions() {
        let params = Params::new().with(
            "tag_servers",
            ParamValue::Nested(Params::new().with_text("id", "3")),
        );
        let dimensions = retrieve(
            &[
                "servers".to_owned(),
                "unknown".to_owned(),
                "tag_servers".to_owned(),
            ],
            window(),
            Some(10),
            &params,
        )
        .unwrap();
        assert_eq!(dimensions.len(), 2);
        assert_eq!(dimensions[1].tag_id(), Some(3));
        assert!(retrieve(&["tag_languages".to_owned()], window(), None, &params).is_err());
    }

    #[test]
    fn the_redis_info_fields_are_parsed_like_the_ruby_client() {
        let info = "# Server\r\nredis_version:8.8.0\r\nused_memory:2338864\r\n";
        assert_eq!(store_name(info), "Redis");
        assert_eq!(store_version(info), Some("8.8.0".to_owned()));
        assert_eq!(store_size(info), 2_338_864);

        let valkey = "valkey_version:8.0.1\r\nredis_version:7.2.4\r\nused_memory:10\r\n";
        assert_eq!(store_name(valkey), "Valkey");
        assert_eq!(store_version(valkey), Some("8.0.1".to_owned()));

        let dragonfly = "dragonfly_version:df-v1.2\r\nused_memory:11\r\n";
        assert_eq!(store_name(dragonfly), "Dragonfly");
        assert_eq!(store_version(dragonfly), Some("df-v1.2".to_owned()));

        assert_eq!(store_size("used_memory:notanumber\r\n"), 0);
    }

    #[test]
    fn the_search_engine_is_named_from_its_distribution() {
        assert_eq!(
            search_engine_name(&json!({ "version": { "distribution": "opensearch" } })),
            "OpenSearch"
        );
        assert_eq!(
            search_engine_name(&json!({ "version": { "number": "8.13.0" } })),
            "Elasticsearch"
        );
        assert_eq!(search_engine_name(&json!({})), "Elasticsearch");
    }

    #[tokio::test]
    async fn a_disabled_search_cluster_is_never_contacted() {
        let disabled = Elasticsearch {
            enabled: false,
            host: "localhost".to_owned(),
            port: 9200,
            ..Elasticsearch::default()
        };
        assert!(disabled.info().await.is_none());
        assert!(disabled.store_size().await.is_none());
    }

    #[test]
    fn the_search_url_follows_the_chewy_host_setting() {
        let plain = Elasticsearch {
            host: "es.internal".to_owned(),
            port: 9200,
            ..Elasticsearch::default()
        };
        assert_eq!(plain.url("/_stats"), "http://es.internal:9200/_stats");

        let scheme = Elasticsearch {
            host: "https://es.internal".to_owned(),
            port: 9243,
            ..Elasticsearch::default()
        };
        assert_eq!(scheme.url("/"), "https://es.internal:9243/");
    }

    #[test]
    fn the_postgresql_version_is_the_first_token() {
        assert_eq!(
            postgresql_version("PostgreSQL 17.10 on aarch64-apple-darwin24"),
            "17.10"
        );
        assert_eq!(postgresql_version("17.10 (Homebrew)"), "17.10");
    }

    #[test]
    fn the_ffmpeg_row_shows_the_release_without_a_packagers_suffix() {
        for (version, shown) in [
            ("7.1.5-0+deb13u1", "7.1.5"),
            ("6.1.1-3ubuntu5", "6.1.1"),
            ("9.1", "9.1"),
            ("n7.1.1", "n7.1.1"),
            ("N-118448-g5f3a4f6b5a", "N-118448-g5f3a4f6b5a"),
            ("2025-01-27-git-959b799c8d", "2025-01-27-git-959b799c8d"),
        ] {
            assert_eq!(ffmpeg_release(version), shown, "{version}");
        }
    }

    #[test]
    fn the_space_rows_carry_a_localised_human_value() {
        let row = space_row("postgresql", "PostgreSQL", 16_996_019, "en");
        assert_eq!(row["value"], json!("16996019"));
        assert_eq!(row["unit"], json!("bytes"));
        assert_eq!(row["human_value"], json!("16.2 MB"));
        assert_eq!(human_size(413, "en"), "413 Bytes");
        assert_eq!(human_size(413, "zz"), "413 Bytes");
    }
}
