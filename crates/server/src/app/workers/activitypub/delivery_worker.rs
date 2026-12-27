use crate::vendor::ruby_json::truthy;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::lib::inline_renderer::{account_ref, Renderer};
use crate::app::lib::request::{Environment, PreparedRequest};
use crate::error::AppResult;
use crate::models::account;
use crate::vendor::stoplight::{Light, RunOutcome, TrackedError};

pub const STOPLIGHT_COOL_OFF_TIME: i64 = 60;
pub const STOPLIGHT_FAILURE_THRESHOLD: f64 = 10.0;
pub const CONTENT_TYPE: &str = "application/activity+json";

pub fn retry_delay(count: u32, jitter: f64) -> f64 {
    let base = f64::from(count).powi(4) + 15.0;
    base + jitter
}

pub fn max_jitter(count: u32) -> f64 {
    0.5 * f64::from(count).powi(4)
}

pub fn light(inbox_url: &str) -> Light {
    let mut light = Light::new(
        inbox_url,
        STOPLIGHT_COOL_OFF_TIME,
        STOPLIGHT_FAILURE_THRESHOLD,
    );
    light.error_tracking_policy.tracked = vec!["Mastodon::UnexpectedResponseError".to_owned()];
    light
}

pub fn synchronization_header(
    followers_uri: &str,
    digest: &str,
    synchronization_url: &str,
) -> String {
    format!("collectionId=\"{followers_uri}\", digest=\"{digest}\", url=\"{synchronization_url}\"")
}

pub fn sends_synchronization(
    disable_followers_synchronization: bool,
    synchronize_followers: bool,
) -> bool {
    !disable_followers_synchronization && synchronize_followers
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivered {
    Performed,
    Unsalvageable,
    Skipped,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Options {
    pub bypass_availability: bool,
    pub sign_with: Option<serde_json::Value>,
    pub synchronize_followers: bool,
}

impl Options {
    pub fn from_value(value: Option<&serde_json::Value>) -> Self {
        let Some(value) = value.and_then(serde_json::Value::as_object) else {
            return Self::default();
        };
        Self {
            bypass_availability: value.get("bypass_availability").is_some_and(truthy),
            sign_with: value.get("sign_with").cloned(),
            synchronize_followers: value.get("synchronize_followers").is_some_and(truthy),
        }
    }
}

#[derive(Clone, Copy)]
pub struct Deliverer<'a> {
    pub renderer: &'a Renderer,
    pub environment: &'a Environment,
    pub disable_followers_synchronization: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct Delivery<'a> {
    pub body: &'a str,
    pub source_account_id: i64,
    pub inbox_url: &'a str,
    pub options: &'a Options,
}

pub async fn perform(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    deliverer: Deliverer<'_>,
    delivery: Delivery<'_>,
    now: chrono::DateTime<chrono::Utc>,
) -> AppResult<()> {
    deliver(pool, redis, deliverer, delivery, now)
        .await
        .map(|_| ())
}

pub async fn deliver(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    deliverer: Deliverer<'_>,
    delivery: Delivery<'_>,
    now: chrono::DateTime<chrono::Utc>,
) -> AppResult<Option<account::AccountRow>> {
    let Deliverer {
        renderer,
        environment,
        disable_followers_synchronization,
    } = deliverer;
    let Delivery {
        body,
        source_account_id,
        inbox_url,
        options,
    } = delivery;
    if !is_available(pool, inbox_url, options.bypass_availability).await? {
        return Ok(None);
    }
    let source = account::find(pool, source_account_id).await?;
    let account_uri = renderer
        .ctx
        .uri_for(&crate::app::lib::activitypub_tag_manager::Target::Account(
            account_ref(&source),
        ))
        .unwrap_or_else(|| source.uri.clone());
    let explicit = options.sign_with.as_ref().and_then(|value| {
        let creator =
            crate::app::lib::activitypub::linked_data_signature::SigningCreator::from_sign_with(
                value,
                &account_uri,
            )?;
        Some((creator.private_key?, creator.key_uri))
    });
    let stored = if explicit.is_none() {
        crate::models::keypair::local_signing_key(pool, source.id, now.naive_utc()).await?
    } else {
        None
    };
    let (private_key, key_id) = if let Some(explicit) = explicit {
        explicit
    } else if let Some(keypair) = stored {
        let process_environment = crate::config::env::process();
        let encryption =
            crate::vendor::active_record_encryption::Config::from_env(process_environment);
        let private_key = match encryption.as_ref() {
            Some(encryption) => keypair
                .private_key(encryption)
                .map_err(|error| crate::error::AppError::Internal(format!("{error:?}")))?,
            None => keypair.encrypted_private_key.clone(),
        }
        .ok_or_else(|| {
            crate::error::AppError::Internal("delivery signer has no private key".to_owned())
        })?;
        (private_key, keypair.full_uri(&account_uri))
    } else {
        let private_key = source.private_key.clone().ok_or_else(|| {
            crate::error::AppError::Internal("delivery signer has no private key".to_owned())
        })?;
        let key_id = renderer.ctx.uris.key_uri_for(
            &crate::app::lib::activitypub_tag_manager::Target::Account(account_ref(&source)),
        );
        (private_key, key_id)
    };
    let draft = crate::app::lib::http_signature_draft::HttpSignatureDraft::from_pem(
        private_key.as_bytes(),
        key_id,
    )
    .map_err(|error| crate::error::AppError::Internal(error.to_string()))?;
    let date = crate::app::services::activitypub_context::http_date(now);
    let mut request = PreparedRequest::new(
        "post",
        inbox_url,
        &date,
        Some(body.as_bytes().to_vec()),
        environment,
    )
    .map_err(crate::error::AppError::from)?;
    request.add_headers("Content-Type", CONTENT_TYPE);
    if sends_synchronization(
        disable_followers_synchronization,
        options.synchronize_followers,
    ) {
        let followers_uri = renderer
            .ctx
            .uris
            .followers_uri_for(&account_ref(&source))
            .ok()
            .flatten();
        let digest = source.remote_followers_hash(pool, redis, inbox_url).await?;
        if let (Some(followers_uri), Some(digest)) = (followers_uri, digest) {
            request.add_headers(
                "Collection-Synchronization",
                &synchronization_header(
                    &followers_uri,
                    &digest,
                    &renderer
                        .ctx
                        .routes
                        .account_followers_synchronization_url(&source.username),
                ),
            );
        }
    }
    let permanently_unavailable = source.decision(false).is_unavailable()
        && !crate::app::lib::inline_renderer::has_deletion_request(pool, source.id).await?;
    let signer = draft.into_request_signer();
    // `request_pool.with(@host)`: a kept-alive connection to the inbox's site.
    let site = crate::vendor::addressable_uri::Uri::parse_str(inbox_url)
        .ok()
        .and_then(|uri| uri.normalized_site())
        .unwrap_or_default();
    let outcome = guarded(redis, inbox_url, now, || async move {
        let code = crate::app::lib::request::detached(move || {
            crate::app::lib::request_pool::RequestPool::current().with(&site, |client| {
                request.perform_with(client, Some(&signer), |response| response.code)
            })
        })
        .await
        .map_err(|error| match error {
            crate::app::lib::request_pool::RequestPoolError::Request(error) => {
                DeliveryError::Request(error)
            }
            crate::app::lib::request_pool::RequestPoolError::Timeout => DeliveryError::PoolTimeout,
        })?;
        classify(code, permanently_unavailable)
    })
    .await?;
    match outcome {
        RunOutcome::Value(delivered) => track_outcome(pool, redis, inbox_url, delivered, now)
            .await
            .map(|()| Some(source)),
        RunOutcome::Blocked(error) => {
            track_outcome(pool, redis, inbox_url, Delivered::Skipped, now).await?;
            Err(crate::error::AppError::Internal(error.to_string()))
        }
        RunOutcome::Failed(error) => {
            track_outcome(pool, redis, inbox_url, Delivered::Skipped, now).await?;
            if error.host_validation() {
                return Err(crate::error::AppError::HostValidation(
                    error.error_message(),
                ));
            }
            Err(crate::error::AppError::Internal(format!(
                "{}: {}",
                error.error_class(),
                error.error_message()
            )))
        }
    }
}

/// Why a delivery failed: the request raised, or the inbox answered with an unexpected code.
#[derive(Debug)]
pub enum DeliveryError {
    Request(crate::app::lib::request::Error),
    Response(u16),
    /// `ConnectionPool::TimeoutError`: no pooled connection to the site came free in time.
    PoolTimeout,
}

impl DeliveryError {
    /// `Mastodon::HostValidationError`: the inbox is a hidden service or a private address.
    fn host_validation(&self) -> bool {
        matches!(
            self,
            Self::Request(
                crate::app::lib::request::Error::HiddenServiceBlocked
                    | crate::app::lib::request::Error::PrivateNetworkAddress(_)
            )
        )
    }
}

impl TrackedError for DeliveryError {
    fn error_class(&self) -> &str {
        if self.host_validation() {
            "Mastodon::HostValidationError"
        } else if matches!(self, Self::PoolTimeout) {
            "ConnectionPool::TimeoutError"
        } else {
            "Mastodon::UnexpectedResponseError"
        }
    }

    fn error_message(&self) -> String {
        match self {
            Self::Request(error) => error.message(),
            Self::Response(code) => code.to_string(),
            Self::PoolTimeout => {
                format!("Waited {} sec", crate::app::lib::request_pool::WAIT_TIMEOUT)
            }
        }
    }
}

pub fn classify(
    code: u16,
    source_permanently_unavailable: bool,
) -> Result<Delivered, DeliveryError> {
    if crate::app::helpers::json_ld_helper::response_successful(code) {
        return Ok(Delivered::Performed);
    }
    if crate::app::helpers::json_ld_helper::response_error_unsalvageable(code)
        || (source_permanently_unavailable && code == 401)
    {
        return Ok(Delivered::Unsalvageable);
    }
    Err(DeliveryError::Response(code))
}

pub fn tracker_host(url_or_host: &str) -> Option<String> {
    if url_or_host.starts_with("https://") || url_or_host.starts_with("http://") {
        crate::vendor::addressable_host::normalize_domain(
            crate::vendor::addressable_uri::Uri::parse_str(url_or_host)
                .ok()?
                .host(),
        )
        .ok()
        .flatten()
    } else {
        Some(url_or_host.to_owned())
    }
}

pub async fn is_available(
    pool: &PgPool,
    inbox_url: &str,
    bypass_availability: bool,
) -> AppResult<bool> {
    if bypass_availability {
        return Ok(true);
    }
    let Some(host) = tracker_host(inbox_url) else {
        return Ok(false);
    };
    crate::app::lib::delivery_failure_tracker::available(pool, &host)
        .await
        .map_err(crate::error::AppError::from)
}

pub async fn track_outcome(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    inbox_url: &str,
    delivered: Delivered,
    now: chrono::DateTime<chrono::Utc>,
) -> AppResult<()> {
    let Some(host) = tracker_host(inbox_url) else {
        return Ok(());
    };
    match delivered {
        Delivered::Performed => {
            crate::app::lib::delivery_failure_tracker::track_success(pool, redis, &host)
                .await
                .map_err(crate::error::AppError::from)
        }
        Delivered::Unsalvageable => Ok(()),
        Delivered::Skipped => crate::app::lib::delivery_failure_tracker::track_failure(
            pool,
            redis,
            &host,
            crate::app::lib::delivery_failure_tracker::Resolution::Days,
            now,
        )
        .await
        .map_err(|error| crate::error::AppError::Internal(error.to_string())),
    }
}
pub async fn guarded<F, Fut>(
    redis: &mut ConnectionManager,
    inbox_url: &str,
    now: chrono::DateTime<chrono::Utc>,
    deliver: F,
) -> Result<RunOutcome<Delivered, DeliveryError>, redis::RedisError>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Result<Delivered, DeliveryError>>,
{
    let light = light(inbox_url);
    let (outcome, _) = light.run(redis, now, deliver).await?;
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_retry_delay_is_quartic_plus_the_custom_jitter() {
        assert_eq!(retry_delay(0, 0.0), 15.0);
        assert_eq!(retry_delay(1, 0.0), 16.0);
        assert_eq!(retry_delay(2, 0.0), 31.0);
        assert_eq!(retry_delay(3, 0.0), 96.0);
        assert_eq!(max_jitter(0), 0.0);
        assert_eq!(max_jitter(2), 8.0);
        assert_eq!(max_jitter(3), 40.5);
        assert_eq!(retry_delay(3, max_jitter(3)), 136.5);
    }

    #[test]
    fn a_response_is_performed_unsalvageable_or_a_tracked_failure() {
        assert_eq!(classify(200, false).ok(), Some(Delivered::Performed));
        assert_eq!(classify(202, false).ok(), Some(Delivered::Performed));
        assert_eq!(classify(404, false).ok(), Some(Delivered::Unsalvageable));
        assert_eq!(classify(410, false).ok(), Some(Delivered::Unsalvageable));

        assert_eq!(
            classify(401, false).unwrap_err().error_class(),
            "Mastodon::UnexpectedResponseError",
            "a 401 from a live account is retried"
        );
        assert_eq!(
            classify(401, true).ok(),
            Some(Delivered::Unsalvageable),
            "a 401 for a permanently unavailable account is given up on"
        );
        assert_eq!(
            classify(500, false).unwrap_err().error_class(),
            "Mastodon::UnexpectedResponseError"
        );
    }

    #[test]
    fn the_synchronization_header_is_sent_unless_the_env_disables_it() {
        assert!(sends_synchronization(false, true));
        assert!(!sends_synchronization(true, true));
        assert!(!sends_synchronization(false, false));

        assert_eq!(
            synchronization_header(
                "https://example.com/users/alice/followers",
                "abc123",
                "https://example.com/users/alice/followers_synchronization"
            ),
            "collectionId=\"https://example.com/users/alice/followers\", \
             digest=\"abc123\", \
             url=\"https://example.com/users/alice/followers_synchronization\""
        );
    }

    #[test]
    fn the_light_is_keyed_by_inbox_and_tracks_only_unexpected_responses() {
        let light = light("https://remote.example/inbox");
        assert_eq!(light.name, "https://remote.example/inbox");
        assert_eq!(light.cool_off_time, 60);
        assert_eq!(light.threshold, 10.0);
        assert!(light
            .error_tracking_policy
            .track("Mastodon::UnexpectedResponseError"));
        assert!(!light.error_tracking_policy.track("Errno::ECONNREFUSED"));
    }

    #[test]
    fn host_validation_is_distinct_from_retryable_delivery_failure() {
        assert_eq!(
            DeliveryError::Request(crate::app::lib::request::Error::HiddenServiceBlocked)
                .error_class(),
            "Mastodon::HostValidationError"
        );
        assert_eq!(
            DeliveryError::Request(crate::app::lib::request::Error::Transport(
                crate::app::lib::request::TransportError::ConnectTimeout
            ))
            .error_class(),
            "Mastodon::UnexpectedResponseError"
        );
    }
}
