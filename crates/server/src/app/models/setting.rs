use crate::vendor::ruby_string::is_blank;
use std::path::{Path, PathBuf};

use chrono::NaiveDateTime;
use openssl::hash::{hash, MessageDigest};
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::config::cache;
use crate::config::env::RailsEnv;
use crate::error::AppResult;
use crate::vendor::psych::{self, Value};

pub const PERMITTED_CLASSES: [&str; 2] = ["ActiveSupport::HashWithIndifferentAccess", "Symbol"];

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Setting {
    pub id: i64,
    pub created_at: Option<NaiveDateTime>,
    pub updated_at: Option<NaiveDateTime>,
    pub value: Option<String>,
    pub var: String,
}

const COLUMNS: &str = "id, created_at, updated_at, value, var";

#[derive(Debug)]
pub enum Error {
    Yaml(psych::Error),
    NotAHash,
    ErbUnsupported,
}

impl Error {
    pub fn ruby_class(&self) -> &'static str {
        match self {
            Error::Yaml(error) => error.ruby_class(),
            Error::NotAHash => "NoMethodError",
            Error::ErbUnsupported => "Psych::Exception",
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Yaml(error) => write!(f, "{}", error.message()),
            Error::NotAHash => write!(f, "config/settings.yml does not parse to a Hash"),
            Error::ErbUnsupported => {
                write!(f, "config/settings.yml carries ERB, which is not ported")
            }
        }
    }
}

impl std::error::Error for Error {}

impl From<psych::Error> for Error {
    fn from(error: psych::Error) -> Self {
        Error::Yaml(error)
    }
}

impl From<Error> for crate::error::AppError {
    fn from(error: Error) -> Self {
        crate::error::AppError::Internal(error.to_string())
    }
}

pub fn settings_path(rails_root: &Path) -> PathBuf {
    rails_root.join("config").join("settings.yml")
}

pub fn defaults_from_env(
    environment: &crate::config::Env,
    rails_env: RailsEnv,
) -> Result<Value, Error> {
    let rails_root = crate::config::paths::rails_root(environment);
    default_settings(
        &std::fs::read_to_string(settings_path(&rails_root)).unwrap_or_default(),
        rails_env,
    )
}

pub fn default_settings(source: &str, rails_env: RailsEnv) -> Result<Value, Error> {
    if source.is_empty() {
        return Ok(Value::Hash(Vec::new()));
    }
    if source.contains("<%") {
        return Err(Error::ErbUnsupported);
    }
    let loaded = psych::safe_load(source, &[], &[], true)?;
    let Some(loaded) = loaded else {
        return Err(Error::NotAHash);
    };
    if loaded.entries().is_none() {
        return Err(Error::NotAHash);
    }
    match loaded.get(rails_env.name()) {
        Some(section) if section.entries().is_some() => Ok(section.clone()),
        _ => Ok(Value::Hash(Vec::new())),
    }
}

pub fn cache_prefix_by_startup(default_settings: &Value) -> String {
    let rendered = psych::inspect(default_settings);
    let digest = hash(MessageDigest::md5(), rendered.as_bytes()).expect("MD5 is available");
    crate::vendor::hex::lower(&digest)
}

pub fn cache_key(prefix: &str, var: &str) -> String {
    format!("rails_settings_cached/{prefix}/{var}")
}

pub fn decode_column(column: Option<&str>) -> Result<Value, Error> {
    let Some(column) = column else {
        return Ok(Value::Null);
    };
    if is_blank(column) {
        return Ok(Value::Null);
    }
    Ok(psych::safe_load(column, &PERMITTED_CLASSES, &[], false)?.unwrap_or(Value::Null))
}

pub fn min_age(value: &Value) -> Option<i64> {
    match value.as_str() {
        Some(raw) => (!is_blank(raw)).then(|| crate::vendor::ruby_coerce::to_i(raw)),
        None => value.as_i64(),
    }
}

pub async fn stored_min_age(pool: &PgPool) -> AppResult<Option<i64>> {
    Ok(match find_by_var(pool, "min_age").await? {
        Some(row) => min_age(&row.value()?),
        None => None,
    })
}

pub fn encode_column(value: &Value) -> Result<String, Error> {
    Ok(psych::dump(value)?)
}

impl Setting {
    pub fn value(&self) -> Result<Value, Error> {
        decode_column(self.value.as_deref())
    }

    pub fn to_param(&self) -> &str {
        &self.var
    }

    pub fn cache_key(&self, prefix: &str) -> String {
        cache_key(prefix, &self.var)
    }
}

pub async fn find_by_var(pool: &PgPool, var: &str) -> AppResult<Option<Setting>> {
    Ok(sqlx::query_as::<_, Setting>(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM settings WHERE var = $1"
    )))
    .bind(var)
    .fetch_optional(pool)
    .await?)
}

pub async fn read(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    prefix: &str,
    defaults: &Value,
    var: &str,
) -> AppResult<Value> {
    let key = cache_key(prefix, var);
    if let Some(hit) = cache::read(redis, &key).await? {
        if let Some(value) = psych::from_tagged_json(&hit) {
            return Ok(value);
        }
    }
    let value = match find_by_var(pool, var).await? {
        Some(row) => row.value()?,
        None => defaults.get(var).cloned().unwrap_or(Value::Null),
    };
    cache::write(redis, &key, &psych::to_tagged_json(&value)).await?;
    Ok(value)
}

pub async fn write(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    prefix: &str,
    var: &str,
    value: &Value,
) -> AppResult<Setting> {
    let column = encode_column(value)?;
    let existing = find_by_var(pool, var).await?;
    let row = match existing {
        Some(row) if row.value.as_deref() == Some(column.as_str()) => return Ok(row),
        Some(row) => {
            sqlx::query_as::<_, Setting>(sqlx::AssertSqlSafe(format!(
            "UPDATE settings SET value = $1, updated_at = NOW() WHERE id = $2 RETURNING {COLUMNS}"
        )))
            .bind(&column)
            .bind(row.id)
            .fetch_one(pool)
            .await?
        }
        None => {
            sqlx::query_as::<_, Setting>(sqlx::AssertSqlSafe(format!(
                "INSERT INTO settings (var, value, created_at, updated_at)
                 VALUES ($1, $2, NOW(), NOW())
                 RETURNING {COLUMNS}"
            )))
            .bind(var)
            .bind(&column)
            .fetch_one(pool)
            .await?
        }
    };
    rewrite_cache(redis, prefix, &row).await?;
    Ok(row)
}

pub async fn rewrite_cache(
    redis: &mut ConnectionManager,
    prefix: &str,
    row: &Setting,
) -> AppResult<()> {
    let value = row.value()?;
    cache::write(
        redis,
        &row.cache_key(prefix),
        &psych::to_tagged_json(&value),
    )
    .await?;
    Ok(())
}

pub async fn destroy(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    prefix: &str,
    var: &str,
) -> AppResult<()> {
    sqlx::query("DELETE FROM settings WHERE var = $1")
        .bind(var)
        .execute(pool)
        .await?;
    cache::delete(redis, &cache_key(prefix, var)).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configured_rails_root_supplies_setting_defaults() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("config")).unwrap();
        std::fs::write(
            root.path().join("config/settings.yml"),
            "production:\n  registrations_mode: approved\n",
        )
        .unwrap();
        let environment = [("RAILS_ROOT".to_owned(), root.path().display().to_string())]
            .into_iter()
            .collect();
        assert_eq!(
            defaults_from_env(&environment, RailsEnv::Production)
                .unwrap()
                .get("registrations_mode")
                .and_then(Value::as_str),
            Some("approved")
        );
    }
}
