//! `Fasp::Capability`: a capability a provider offers, enabled or not on this server.

use chrono::{DateTime, NaiveDateTime, Utc};
use sqlx::{PgConnection, PgPool};

use crate::error::{AppError, AppResult};
use crate::models::fasp::provider::Provider;

pub const COLUMNS: &str = "id, enabled, name, version, fasp_provider_id, created_at, updated_at";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Capability {
    pub id: i64,
    pub enabled: bool,
    pub name: String,
    pub version: String,
    pub fasp_provider_id: i64,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

/// The assignable attributes of a capability as they stand in memory; `None` is `nil`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Values {
    pub enabled: Option<bool>,
    pub name: Option<String>,
    pub version: Option<String>,
}

impl Values {
    /// A new record's attributes: the column defaults.
    pub fn new_record() -> Self {
        Self {
            enabled: Some(false),
            name: None,
            version: None,
        }
    }
}

/// `#major_version`: `version.split('.').first`; `split` drops trailing empty fields, so a
/// version of nothing but dots has none.
pub fn major_version(version: &str) -> Option<&str> {
    if version.chars().all(|character| character == '.') {
        return None;
    }
    version.split('.').next()
}

/// The path `#update_remote_capability` posts to, or deletes, for the capability.
pub fn activation_path(name: &str, version: &str) -> String {
    format!(
        "/capabilities/{name}/{}/activation",
        major_version(version).unwrap_or_default()
    )
}

/// Who `#update_remote_capability` talks to, and how.
pub struct Remote<'a> {
    pub pool: &'a PgPool,
    pub redis: &'a mut redis::aio::ConnectionManager,
    pub environment: &'a crate::app::lib::request::Environment,
    pub now: DateTime<Utc>,
}

impl Capability {
    pub fn values(&self) -> Values {
        Values {
            enabled: Some(self.enabled),
            name: Some(self.name.clone()),
            version: Some(self.version.clone()),
        }
    }

    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM fasp_capabilities WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    /// `provider.fasp_capabilities`, unordered as the association is.
    pub async fn for_provider(pool: &PgPool, fasp_provider_id: i64) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM fasp_capabilities WHERE fasp_provider_id = $1"
        )))
        .bind(fasp_provider_id)
        .fetch_all(pool)
        .await?)
    }

    /// `#save` after `values` were assigned: nothing happens without a change; otherwise
    /// `before_update :update_remote_capability` tells the provider when `enabled` changed,
    /// then the row is updated.
    pub async fn save(
        &self,
        connection: &mut PgConnection,
        remote: &mut Remote<'_>,
        provider: &Provider,
        values: &Values,
    ) -> AppResult<Self> {
        if *values == self.values() {
            return Ok(self.clone());
        }
        if let Some((verb, path)) = remote_capability_request(self.enabled, values)? {
            crate::app::lib::fasp_request::perform(
                remote.pool,
                remote.redis,
                remote.environment,
                provider,
                verb,
                &path,
                None,
                remote.now,
            )
            .await
            .map_err(|error| AppError::Internal(error.to_string()))?;
        }
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE fasp_capabilities SET enabled = $2, name = $3, version = $4, \
             updated_at = $5 WHERE id = $1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(values.enabled)
        .bind(values.name.as_deref())
        .bind(values.version.as_deref())
        .bind(remote.now.naive_utc())
        .fetch_one(&mut *connection)
        .await?)
    }

    /// `#update!(enabled:)`.
    pub async fn update_enabled(
        &self,
        pool: &PgPool,
        remote: &mut Remote<'_>,
        provider: &Provider,
        enabled: bool,
    ) -> AppResult<Self> {
        let values = Values {
            enabled: Some(enabled),
            ..self.values()
        };
        let mut connection = pool.acquire().await?;
        self.save(&mut connection, remote, provider, &values).await
    }
}

/// A capability built through the provider's association and saved with it.
pub async fn insert(
    connection: &mut PgConnection,
    fasp_provider_id: i64,
    values: &Values,
    now: DateTime<Utc>,
) -> AppResult<Capability> {
    Ok(sqlx::query_as::<_, Capability>(sqlx::AssertSqlSafe(format!(
        "INSERT INTO fasp_capabilities \
         (enabled, name, version, fasp_provider_id, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, $5, $5) RETURNING {COLUMNS}"
    )))
    .bind(values.enabled)
    .bind(values.name.as_deref())
    .bind(values.version.as_deref())
    .bind(fasp_provider_id)
    .bind(now.naive_utc())
    .fetch_one(&mut *connection)
    .await?)
}

/// `#update_remote_capability`'s request: none unless `enabled` changed; then a POST that
/// activates the capability or a DELETE that deactivates it.
pub fn remote_capability_request(
    enabled_was: bool,
    values: &Values,
) -> AppResult<Option<(&'static str, String)>> {
    if values.enabled == Some(enabled_was) {
        return Ok(None);
    }
    // `version.split('.')` raises on a nil version.
    let version = values
        .version
        .as_deref()
        .ok_or_else(|| AppError::Internal("undefined method 'split' for nil".to_owned()))?;
    let path = activation_path(values.name.as_deref().unwrap_or_default(), version);
    // `if enabled?`: a nil `enabled` deactivates.
    let verb = if values.enabled == Some(true) {
        "post"
    } else {
        "delete"
    };
    Ok(Some((verb, path)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_activation_path_uses_the_major_version() {
        assert_eq!(
            activation_path("trends", "1.2.3"),
            "/capabilities/trends/1/activation"
        );
        assert_eq!(activation_path("x", "2"), "/capabilities/x/2/activation");
        assert_eq!(activation_path("x", ""), "/capabilities/x//activation");
        assert_eq!(activation_path("x", "."), "/capabilities/x//activation");
    }
}
