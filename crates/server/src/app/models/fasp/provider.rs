use crate::vendor::ruby_string::is_blank;
use chrono::{DateTime, Duration, NaiveDateTime, Utc};
use openssl::pkey::{Id, PKey};
use serde_json::Value;
use sqlx::PgPool;

use super::capability::{self, Capability};
use crate::app::lib::delivery_failure_tracker;
use crate::app::lib::validation_error_formatter::ToEntry;
use crate::error::{AppError, AppResult};
use crate::vendor::base64;

pub const COLUMNS: &str = "fasp_providers.id, fasp_providers.base_url, fasp_providers.confirmed, \
                           fasp_providers.contact_email, fasp_providers.created_at, fasp_providers.delivery_last_failed_at, \
                           fasp_providers.fediverse_account, fasp_providers.name, fasp_providers.privacy_policy, \
                           fasp_providers.provider_public_key_pem, fasp_providers.remote_identifier, fasp_providers.server_private_key_pem, \
                           fasp_providers.sign_in_url, fasp_providers.updated_at";

pub const DEBUG_CALL_PATH: &str = "/debug/v0/callback/logs";

pub const PROVIDER_INFO_PATH: &str = "/provider_info";

pub fn retry_interval() -> Duration {
    Duration::hours(1)
}

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Provider {
    pub id: i64,
    pub base_url: String,
    pub confirmed: bool,
    pub contact_email: Option<String>,
    pub created_at: NaiveDateTime,
    pub delivery_last_failed_at: Option<NaiveDateTime>,
    pub fediverse_account: Option<String>,
    pub name: String,
    pub privacy_policy: Option<Value>,
    pub provider_public_key_pem: String,
    pub remote_identifier: String,
    pub server_private_key_pem: String,
    pub sign_in_url: Option<String>,
    pub updated_at: NaiveDateTime,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NewProvider {
    pub name: Option<String>,
    pub base_url: Option<String>,
    pub remote_identifier: Option<String>,
    pub provider_public_key_base64: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    NameBlank,
    BaseUrlBlank,
    BaseUrlInvalid,
    ProviderPublicKeyPemBlank,
    RemoteIdentifierBlank,
}

pub const MODEL_NAME: &str = "fasp/provider";

impl crate::app::lib::validation_error_formatter::ToEntry for Error {
    fn entry(self) -> crate::app::lib::validation_error_formatter::Entry {
        match self {
            Self::NameBlank => {
                crate::app::lib::validation_error_formatter::Entry::new(MODEL_NAME, "name", "blank")
            }
            Self::BaseUrlBlank => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "base_url", "blank",
            ),
            Self::BaseUrlInvalid => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "base_url", "invalid",
            ),
            Self::ProviderPublicKeyPemBlank => {
                crate::app::lib::validation_error_formatter::Entry::new(
                    MODEL_NAME,
                    "provider_public_key_pem",
                    "blank",
                )
            }
            Self::RemoteIdentifierBlank => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "remote_identifier",
                "blank",
            ),
        }
    }
}

pub fn validate(
    name: Option<&str>,
    base_url: Option<&str>,
    provider_public_key_pem: Option<&str>,
    remote_identifier: Option<&str>,
) -> Vec<Error> {
    let mut errors = Vec::new();
    if crate::vendor::ruby_string::is_nil_or_blank(name) {
        errors.push(Error::NameBlank);
    }
    if crate::vendor::ruby_string::is_nil_or_blank(base_url) {
        errors.push(Error::BaseUrlBlank);
    }
    if !base_url.is_some_and(crate::validators::url::is_compliant) {
        errors.push(Error::BaseUrlInvalid);
    }
    if crate::vendor::ruby_string::is_nil_or_blank(provider_public_key_pem) {
        errors.push(Error::ProviderPublicKeyPemBlank);
    }
    if crate::vendor::ruby_string::is_nil_or_blank(remote_identifier) {
        errors.push(Error::RemoteIdentifierBlank);
    }
    errors
}

pub fn generate_server_private_key_pem() -> Result<String, openssl::error::ErrorStack> {
    let key = PKey::generate_ed25519()?;
    Ok(String::from_utf8(key.private_key_to_pem_pkcs8()?).expect("PEM is ASCII"))
}

pub fn provider_public_key_pem_from_base64(value: &str) -> Option<String> {
    if is_blank(value) {
        return None;
    }
    let raw = base64::strict_decode64(value).ok()?;
    let key = PKey::public_key_from_raw_bytes(&raw, Id::ED25519).ok()?;
    let pem = key.public_key_to_pem().ok()?;
    String::from_utf8(pem).ok()
}

impl Provider {
    /// `#capability_enabled?`.
    pub async fn is_capability_enabled(
        &self,
        pool: &PgPool,
        capability_name: &str,
    ) -> AppResult<bool> {
        if !self.confirmed {
            return Ok(false);
        }
        Ok(sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM fasp_capabilities \
             WHERE fasp_provider_id = $1 AND name = $2 AND enabled = TRUE)",
        )
        .bind(self.id)
        .bind(capability_name)
        .fetch_one(pool)
        .await?)
    }

    /// The host `#delivery_failure_tracker` (`DeliveryFailureTracker.new(base_url)`) tracks.
    pub fn delivery_failure_host(&self) -> String {
        // A provider's base URL is validated, so it has a host.
        delivery_failure_tracker::host_for(&self.base_url).unwrap_or_default()
    }

    pub fn server_public_key_base64(&self) -> Option<String> {
        let key = PKey::private_key_from_pem(self.server_private_key_pem.as_bytes()).ok()?;
        let raw = key.raw_public_key().ok()?;
        Some(base64::strict_encode64(&raw))
    }

    pub fn provider_public_key_raw(&self) -> Option<Vec<u8>> {
        let key = PKey::public_key_from_pem(self.provider_public_key_pem.as_bytes()).ok()?;
        key.raw_public_key().ok()
    }

    pub fn provider_public_key_fingerprint(&self) -> Option<String> {
        let raw = self.provider_public_key_raw()?;
        let digest = openssl::hash::hash(openssl::hash::MessageDigest::sha256(), &raw).ok()?;
        Some(base64::strict_encode64(&digest))
    }

    pub fn url(&self, path: &str) -> String {
        crate::app::lib::fasp_request::url(&self.base_url, path)
    }

    pub fn is_retry_worthwhile(&self, now: DateTime<Utc>) -> bool {
        let Some(last_failed) = self.delivery_last_failed_at else {
            return false;
        };
        now.checked_sub_signed(retry_interval())
            .is_some_and(|boundary| last_failed < boundary.naive_utc())
    }

    pub async fn is_available(&self, pool: &PgPool, now: DateTime<Utc>) -> AppResult<bool> {
        let available = delivery_failure_tracker::available(pool, &self.delivery_failure_host())
            .await
            .map_err(|error| AppError::Internal(error.to_string()))?;
        Ok(available || self.is_retry_worthwhile(now))
    }

    pub async fn update_availability(&self, pool: &PgPool, now: DateTime<Utc>) -> AppResult<Self> {
        let available = delivery_failure_tracker::available(pool, &self.delivery_failure_host())
            .await
            .map_err(|error| AppError::Internal(error.to_string()))?;
        let stamp = (!available).then(|| now.naive_utc());
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE fasp_providers SET delivery_last_failed_at = $2, \
             updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(stamp)
        .fetch_one(pool)
        .await?)
    }

    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM fasp_providers WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn find_confirmed(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM fasp_providers WHERE confirmed = TRUE AND id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn create(pool: &PgPool, attributes: &NewProvider) -> AppResult<Self> {
        let provider_public_key_pem = attributes
            .provider_public_key_base64
            .as_deref()
            .filter(|value| !is_blank(value))
            .map(|value| {
                provider_public_key_pem_from_base64(value).ok_or_else(|| {
                    AppError::Internal("the FASP public key is unreadable".to_owned())
                })
            })
            .transpose()?;

        let errors = validate(
            attributes.name.as_deref(),
            attributes.base_url.as_deref(),
            provider_public_key_pem.as_deref(),
            attributes.remote_identifier.as_deref(),
        );
        if !errors.is_empty() {
            let messages: Vec<String> = errors.into_iter().map(Error::message).collect();
            return Err(AppError::Internal(format!(
                "Validation failed: {}",
                messages.join(", ")
            )));
        }

        let server_private_key_pem = generate_server_private_key_pem()
            .map_err(|error| AppError::Internal(error.to_string()))?;

        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO fasp_providers \
             (name, base_url, remote_identifier, provider_public_key_pem, server_private_key_pem, \
              confirmed, created_at, updated_at) \
             VALUES ($1,$2,$3,$4,$5,FALSE,\
                     (now() AT TIME ZONE 'UTC'),(now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
        )))
        .bind(attributes.name.as_deref().unwrap_or_default())
        .bind(attributes.base_url.as_deref().unwrap_or_default())
        .bind(attributes.remote_identifier.as_deref().unwrap_or_default())
        .bind(provider_public_key_pem.unwrap_or_default())
        .bind(server_private_key_pem)
        .fetch_one(pool)
        .await?)
    }

    pub async fn confirmed(pool: &PgPool) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM fasp_providers WHERE confirmed = TRUE ORDER BY id"
        )))
        .fetch_all(pool)
        .await?)
    }

    /// `.with_capability(name)`: `joins(:fasp_capabilities)`, so a provider with the capability
    /// enabled in several versions appears once for each.
    pub async fn with_capability(pool: &PgPool, capability_name: &str) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM fasp_providers \
             INNER JOIN fasp_capabilities ON fasp_capabilities.fasp_provider_id = fasp_providers.id \
             WHERE fasp_capabilities.name = $1 AND fasp_capabilities.enabled = TRUE \
             ORDER BY fasp_providers.id"
        )))
        .bind(capability_name)
        .fetch_all(pool)
        .await?)
    }

    /// `#update_info!(confirm:)`: fetches the provider's info and, in one transaction, records
    /// it, confirms the provider when asked, drops the capabilities it no longer lists and
    /// adds the ones it newly lists.
    pub async fn update_info(
        &self,
        remote: &mut capability::Remote<'_>,
        confirm: bool,
    ) -> AppResult<Self> {
        let provider_info = crate::app::lib::fasp_request::perform(
            remote.pool,
            remote.redis,
            remote.environment,
            self,
            "get",
            PROVIDER_INFO_PATH,
            None,
            remote.now,
        )
        .await
        .map_err(|error| AppError::Internal(error.to_string()))?;
        self.record_info(remote.pool, provider_info.as_ref(), confirm, remote.now)
            .await
    }

    /// The writes of `#update_info!` once the provider info is fetched.
    pub async fn record_info(
        &self,
        pool: &PgPool,
        provider_info: Option<&Value>,
        confirm: bool,
        now: DateTime<Utc>,
    ) -> AppResult<Self> {
        // `provider_info['privacyPolicy']` raises unless the response is a JSON object.
        let Some(Value::Object(provider_info)) = provider_info else {
            return Err(AppError::Internal(
                "undefined method '[]' for the provider info".to_owned(),
            ));
        };
        let capabilities_info = provider_capabilities(provider_info)?;

        let mut tx = pool.begin().await?;
        let names: Vec<&str> = capabilities_info
            .iter()
            .filter_map(|(name, _)| name.as_deref())
            .collect();
        // `fasp_capabilities.where.not(name: names).destroy_all`; `name` is never NULL.
        sqlx::query(
            "DELETE FROM fasp_capabilities WHERE fasp_provider_id = $1 AND NOT (name = ANY($2))",
        )
        .bind(self.id)
        .bind(&names)
        .execute(&mut *tx)
        .await?;
        // `fasp_capabilities.find_or_create_by!(name:, version:)`.
        for (name, version) in &capabilities_info {
            let found: Option<i64> = sqlx::query_scalar(
                "SELECT id FROM fasp_capabilities \
                 WHERE fasp_provider_id = $1 AND name IS NOT DISTINCT FROM $2 \
                 AND version IS NOT DISTINCT FROM $3 LIMIT 1",
            )
            .bind(self.id)
            .bind(name.as_deref())
            .bind(version.as_deref())
            .fetch_optional(&mut *tx)
            .await?;
            if found.is_none() {
                capability::insert(
                    &mut tx,
                    self.id,
                    &capability::Values {
                        name: name.clone(),
                        version: version.clone(),
                        ..capability::Values::new_record()
                    },
                    now,
                )
                .await?;
            }
        }

        let string = |key: &str| {
            provider_info
                .get(key)
                .and_then(crate::vendor::active_model::cast_string_json)
        };
        let privacy_policy = provider_info
            .get("privacyPolicy")
            .filter(|value| !value.is_null())
            .cloned();
        let sign_in_url = string("signInUrl");
        let contact_email = string("contactEmail");
        let fediverse_account = string("fediverseAccount");
        let confirmed = self.confirmed || confirm;
        // `save!` writes, and touches `updated_at`, only when an attribute changed.
        let changed = confirmed != self.confirmed
            || privacy_policy != self.privacy_policy
            || sign_in_url != self.sign_in_url
            || contact_email != self.contact_email
            || fediverse_account != self.fediverse_account;
        let provider = if changed {
            sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
                "UPDATE fasp_providers SET confirmed = $2, privacy_policy = $3, sign_in_url = $4, \
                 contact_email = $5, fediverse_account = $6, updated_at = $7 \
                 WHERE id = $1 RETURNING {COLUMNS}"
            )))
            .bind(self.id)
            .bind(confirmed)
            .bind(&privacy_policy)
            .bind(&sign_in_url)
            .bind(&contact_email)
            .bind(&fediverse_account)
            .bind(now.naive_utc())
            .fetch_one(&mut *tx)
            .await?
        } else {
            self.clone()
        };
        tx.commit().await?;
        Ok(provider)
    }

    pub async fn ordered(pool: &PgPool) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM fasp_providers ORDER BY confirmed ASC, created_at DESC"
        )))
        .fetch_all(pool)
        .await?)
    }

    /// `#destroy`: each `has_many` is `dependent: :delete_all`.
    pub async fn destroy(&self, pool: &PgPool) -> AppResult<()> {
        let mut tx = pool.begin().await?;
        for table in [
            "fasp_backfill_requests",
            "fasp_debug_callbacks",
            "fasp_subscriptions",
            "fasp_capabilities",
        ] {
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "DELETE FROM {table} WHERE fasp_provider_id = $1"
            )))
            .bind(self.id)
            .execute(&mut *tx)
            .await?;
        }
        sqlx::query("DELETE FROM fasp_providers WHERE id = $1")
            .bind(self.id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    /// `DebugConcern#perform_debug_call`.
    pub async fn perform_debug_call(&self, remote: &mut capability::Remote<'_>) -> AppResult<()> {
        crate::app::lib::fasp_request::perform(
            remote.pool,
            remote.redis,
            remote.environment,
            self,
            "post",
            DEBUG_CALL_PATH,
            Some(&serde_json::json!({ "hello": "world" })),
            remote.now,
        )
        .await
        .map(|_| ())
        .map_err(|error| AppError::Internal(error.to_string()))
    }
}

/// `#enabled_capabilities`: the ids of the enabled `fasp_capabilities` (upstream maps `&:id`).
pub fn enabled_capabilities(capabilities: &[Capability]) -> Vec<i64> {
    capabilities
        .iter()
        .filter(|capability| capability.enabled)
        .map(|capability| capability.id)
        .collect()
}

/// `provider_info['capabilities'] || []`, each entry's `['id']` and `['version']`.
fn provider_capabilities(
    provider_info: &serde_json::Map<String, Value>,
) -> AppResult<Vec<(Option<String>, Option<String>)>> {
    let entries = match provider_info.get("capabilities") {
        None | Some(Value::Null | Value::Bool(false)) => return Ok(Vec::new()),
        Some(Value::Array(entries)) => entries,
        Some(other) => {
            return Err(AppError::Internal(format!(
                "undefined method 'map' for the capabilities {other}"
            )))
        }
    };
    entries
        .iter()
        .map(|entry| {
            // Anything but a Hash fails on `['id']` or, later, the NOT NULL `name`.
            let Value::Object(entry) = entry else {
                return Err(AppError::Internal(format!(
                    "undefined method '[]' for the capability {entry}"
                )));
            };
            let field = |key: &str| {
                entry
                    .get(key)
                    .and_then(crate::vendor::active_model::cast_string_json)
            };
            Ok((field("id"), field("version")))
        })
        .collect()
}
