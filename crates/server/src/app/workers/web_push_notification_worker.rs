use crate::vendor::base64::urlsafe_encode64;
use chrono::{DateTime, Duration, Utc};
use sqlx::PgPool;

use crate::app::lib::inline_renderer::Renderer;
use crate::app::lib::request::{Environment, PreparedRequest};
use crate::app::lib::request_pool::RequestPool;
use crate::app::lib::web_push_request::{self, WebPushRequest};
use crate::app::serializers::web_notification;
use crate::models::notification::{NotificationRow, NotificationType};
use crate::models::web_push_subscription::WebPushSubscription;
use crate::vendor::webpush::VapidKey;

pub const TTL_SECONDS: i64 = 48 * 60 * 60;
pub const URGENCY: &str = "normal";

#[derive(Debug, Clone)]
pub struct Config {
    pub request: Environment,
    pub vapid: VapidKey,
    pub contact_email: String,
    pub secret_key_base: String,
}

impl Config {
    pub fn resolve(
        env: &crate::config::Env,
        request: &Environment,
        secret_key_base: &str,
        contact_email: String,
    ) -> crate::error::AppResult<Self> {
        let key = |name: &str| {
            crate::config::env::get(env, name)
                .ok_or_else(|| crate::error::AppError::Internal(format!("{name} is required")))
        };
        let public_key = key("VAPID_PUBLIC_KEY")?;
        let private_key = key("VAPID_PRIVATE_KEY")?;
        Ok(Self {
            request: request.clone(),
            vapid: vapid_key(public_key, private_key)?,
            contact_email,
            secret_key_base: secret_key_base.to_owned(),
        })
    }
}

/// The parsed key pair, kept while the env's keys stay the same: parsing checks the EC key.
fn vapid_key(public_key: &str, private_key: &str) -> crate::error::AppResult<VapidKey> {
    static PARSED: std::sync::Mutex<Option<(String, String, VapidKey)>> =
        std::sync::Mutex::new(None);
    let mut parsed = PARSED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((public, private, key)) = parsed.as_ref() {
        if public == public_key && private == private_key {
            return Ok(key.clone());
        }
    }
    let key = VapidKey::from_keys(public_key, private_key)
        .map_err(|error| crate::error::AppError::Internal(error.to_string()))?;
    *parsed = Some((public_key.to_owned(), private_key.to_owned(), key.clone()));
    Ok(key)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Missing,
    Expired,
    InvalidSubscriptionRemoved,
    ActivityMissing,
    NotPushable,
    Sent(u16),
    SubscriptionRemoved(u16),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResponseAction {
    Sent,
    RemoveSubscription,
    Retry,
}

fn response_action(code: u16) -> ResponseAction {
    if (400..=499).contains(&code) && !matches!(code, 408 | 429) {
        ResponseAction::RemoveSubscription
    } else if (200..300).contains(&code) {
        ResponseAction::Sent
    } else {
        ResponseAction::Retry
    }
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    App(#[from] crate::error::AppError),
    #[error("Web Push request failed: {0}")]
    Request(String),
    #[error(transparent)]
    WebPushRequest(#[from] web_push_request::Error),
    #[error("unexpected Web Push response: HTTP {0}")]
    UnexpectedResponse(u16),
}

pub async fn perform(
    pool: &PgPool,
    renderer: &Renderer,
    config: &Config,
    subscription_id: i64,
    notification_id: i64,
    now: DateTime<Utc>,
) -> Result<Outcome, Error> {
    let subscription = match WebPushSubscription::find(pool, subscription_id).await {
        Ok(row) => row,
        Err(crate::error::AppError::NotFound)
        | Err(crate::error::AppError::Db(sqlx::Error::RowNotFound)) => {
            return Ok(Outcome::Missing);
        }
        Err(error) => return Err(error.into()),
    };
    let notification = match NotificationRow::find(pool, notification_id).await {
        Ok(row) => row,
        Err(crate::error::AppError::Db(sqlx::Error::RowNotFound))
        | Err(crate::error::AppError::NotFound) => return Ok(Outcome::Missing),
        Err(error) => return Err(error.into()),
    };

    if notification.updated_at < (now - Duration::seconds(TTL_SECONDS)).naive_utc() {
        return Ok(Outcome::Expired);
    }

    if !subscription.valid_persisted(pool).await? {
        subscription.destroy(pool).await?;
        return Ok(Outcome::InvalidSubscriptionRemoved);
    }
    if !notification.activity_exists(pool).await? {
        return Ok(Outcome::ActivityMissing);
    }

    let kind = match notification.resolved_type() {
        Some(NotificationType::Known(kind)) => kind.name().to_owned(),
        Some(NotificationType::Other(kind)) => kind,
        None => return Ok(Outcome::NotPushable),
    };
    if !subscription
        .pushable_for_notification(
            pool,
            &kind,
            notification.account_id,
            notification.from_account_id,
        )
        .await?
    {
        return Ok(Outcome::NotPushable);
    }

    let document = web_notification::render(pool, renderer, &notification, &subscription).await?;
    let json = crate::vendor::active_support_json::encode(&document);
    let web_push_request = WebPushRequest::new(&subscription, &config.vapid, &config.contact_email);
    let request = prepare_request(renderer, config, &web_push_request, json.as_bytes(), now)?;
    let audience = web_push_request.audience()?;
    let code = crate::app::lib::request::detached(move || {
        RequestPool::current().with(&audience, |client| {
            request.perform_with(client, None, |response| response.code)
        })
    })
    .await
    .map_err(|error| Error::Request(format!("{error:?}")))?;
    match response_action(code) {
        ResponseAction::RemoveSubscription => {
            subscription.destroy(pool).await?;
            Ok(Outcome::SubscriptionRemoved(code))
        }
        ResponseAction::Sent => Ok(Outcome::Sent(code)),
        ResponseAction::Retry => Err(Error::UnexpectedResponse(code)),
    }
}

pub fn prepare_request(
    renderer: &Renderer,
    config: &Config,
    web_push_request: &WebPushRequest<'_>,
    json: &[u8],
    now: DateTime<Utc>,
) -> Result<PreparedRequest, Error> {
    let unsubscribe = renderer.ctx.routes.api_web_push_subscription_url(
        &web_push_request
            .subscription()
            .generate_unsubscribe_token_at(&config.secret_key_base, now),
    );
    let date = httpdate::fmt_http_date(now.into());

    if web_push_request.standard() {
        let payload = web_push_request.standard_encrypt(json)?;
        let mut request = PreparedRequest::new(
            "post",
            web_push_request.endpoint(),
            &date,
            Some(payload),
            &config.request,
        )
        .map_err(|error| Error::Request(format!("{error:?}")))?;
        request
            .add_headers("Content-Type", "application/octet-stream")
            .add_headers("Ttl", &TTL_SECONDS.to_string())
            .add_headers("Urgency", URGENCY)
            .add_headers("Content-Encoding", "aes128gcm")
            .add_headers(
                "Authorization",
                &web_push_request.standard_authorization_header(now)?,
            )
            .add_headers("Unsubscribe-URL", &unsubscribe);
        Ok(request)
    } else {
        let payload = web_push_request.legacy_encrypt(json)?;
        let mut request = PreparedRequest::new(
            "post",
            web_push_request.endpoint(),
            &date,
            Some(payload.ciphertext),
            &config.request,
        )
        .map_err(|error| Error::Request(format!("{error:?}")))?;
        request
            .add_headers("Content-Type", "application/octet-stream")
            .add_headers("Ttl", &TTL_SECONDS.to_string())
            .add_headers("Urgency", URGENCY)
            .add_headers("Content-Encoding", "aesgcm")
            .add_headers(
                "Encryption",
                &format!("salt={}", urlsafe_encode64(&payload.salt, false)),
            )
            .add_headers(
                "Crypto-Key",
                &format!(
                    "dh={};{}",
                    urlsafe_encode64(&payload.server_public_key, false),
                    web_push_request.crypto_key_header()
                ),
            )
            .add_headers(
                "Authorization",
                &web_push_request.legacy_authorization_header(now)?,
            )
            .add_headers("Unsubscribe-URL", &unsubscribe);
        Ok(request)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openssl::bn::BigNumContext;
    use openssl::ec::{EcGroup, EcKey, PointConversionForm};
    use openssl::nid::Nid;
    use serde_json::Value;

    fn keys() -> (VapidKey, String, String) {
        let fixture: Value = serde_json::from_str(include_str!(
            "../../../tests/fixtures/webpush_encryption.json"
        ))
        .unwrap();
        let der = crate::vendor::base64::strict_decode64(fixture["private_key"].as_str().unwrap())
            .unwrap();
        let key = EcKey::private_key_from_der(&der).unwrap();
        let group = EcGroup::from_curve_name(Nid::X9_62_PRIME256V1).unwrap();
        let mut context = BigNumContext::new().unwrap();
        let public = key
            .public_key()
            .to_bytes(&group, PointConversionForm::UNCOMPRESSED, &mut context)
            .unwrap();
        let vapid = VapidKey::from_keys(
            &urlsafe_encode64(&public, true),
            &urlsafe_encode64(&key.private_key().to_vec(), true),
        )
        .unwrap();
        (
            vapid,
            fixture["p256dh"].as_str().unwrap().to_owned(),
            fixture["auth"].as_str().unwrap().to_owned(),
        )
    }

    fn renderer() -> Renderer {
        let mut env = crate::config::Env::new();
        env.insert("LOCAL_DOMAIN".to_owned(), "social.example".to_owned());
        env.insert("WEB_DOMAIN".to_owned(), "web.example".to_owned());
        env.insert("LOCAL_HTTPS".to_owned(), "true".to_owned());
        env.insert("RAILS_ENV".to_owned(), "test".to_owned());
        Renderer::resolve(&env, crate::config::RailsEnv::Test)
    }

    fn config(vapid: VapidKey) -> Config {
        Config {
            request: Environment {
                user_agent: "Mastodon/test".to_owned(),
                transport: crate::app::lib::request::Transport::default(),
                exceptions: Vec::new(),
            },
            vapid,
            contact_email: "admin@example.com".to_owned(),
            secret_key_base: "worker-secret".to_owned(),
        }
    }

    fn subscription(standard: bool, p256dh: String, auth: String) -> WebPushSubscription {
        WebPushSubscription {
            id: 42,
            data: None,
            endpoint: "HTTPS://Push.Example:443/messages/abc".to_owned(),
            key_auth: auth,
            key_p256dh: p256dh,
            standard,
            created_at: DateTime::UNIX_EPOCH.naive_utc(),
            updated_at: DateTime::UNIX_EPOCH.naive_utc(),
            access_token_id: 1,
            user_id: 2,
        }
    }

    #[test]
    fn request_headers_match_both_upstream_formats() {
        let (vapid, p256dh, auth) = keys();
        let config = config(vapid);
        let renderer = renderer();
        let now = DateTime::from_timestamp(1_700_000_000, 0).unwrap();

        let standard_subscription = subscription(true, p256dh.clone(), auth.clone());
        let standard_web_push_request =
            WebPushRequest::new(&standard_subscription, &config.vapid, &config.contact_email);
        let standard = prepare_request(
            &renderer,
            &config,
            &standard_web_push_request,
            br#"{"hello":"world"}"#,
            now,
        )
        .unwrap();
        assert_eq!(
            standard.headers().get("Content-Type"),
            Some("application/octet-stream")
        );
        assert_eq!(standard.headers().get("Ttl"), Some("172800"));
        assert_eq!(standard.headers().get("Urgency"), Some("normal"));
        assert_eq!(
            standard.headers().get("Content-Encoding"),
            Some("aes128gcm")
        );
        assert!(standard
            .headers()
            .get("Authorization")
            .unwrap()
            .starts_with("vapid t="));
        assert!(standard
            .headers()
            .get("Unsubscribe-URL")
            .unwrap()
            .starts_with("https://web.example/api/web/push_subscriptions/"));

        let legacy_subscription = subscription(false, p256dh, auth);
        let legacy_web_push_request =
            WebPushRequest::new(&legacy_subscription, &config.vapid, &config.contact_email);
        let legacy = prepare_request(
            &renderer,
            &config,
            &legacy_web_push_request,
            br#"{"hello":"world"}"#,
            now,
        )
        .unwrap();
        assert_eq!(legacy.headers().get("Content-Encoding"), Some("aesgcm"));
        assert!(legacy
            .headers()
            .get("Encryption")
            .unwrap()
            .starts_with("salt="));
        let crypto = legacy.headers().get("Crypto-Key").unwrap();
        assert!(crypto.starts_with("dh="));
        assert!(crypto.contains(";p256ecdsa="));
        assert!(legacy
            .headers()
            .get("Authorization")
            .unwrap()
            .starts_with("WebPush "));
    }

    #[test]
    fn response_disposition_matches_the_worker_rescue_policy() {
        for code in 100..=599 {
            let expected = if (400..=499).contains(&code) && !matches!(code, 408 | 429) {
                ResponseAction::RemoveSubscription
            } else if (200..300).contains(&code) {
                ResponseAction::Sent
            } else {
                ResponseAction::Retry
            };
            assert_eq!(response_action(code), expected, "HTTP {code}");
        }
        assert_eq!(response_action(400), ResponseAction::RemoveSubscription);
        assert_eq!(response_action(408), ResponseAction::Retry);
        assert_eq!(response_action(429), ResponseAction::Retry);
        assert_eq!(response_action(499), ResponseAction::RemoveSubscription);
        assert_eq!(response_action(500), ResponseAction::Retry);
    }
}
