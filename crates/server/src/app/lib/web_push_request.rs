use chrono::{DateTime, Duration, Utc};

use crate::models::web_push_subscription::WebPushSubscription;
use crate::vendor::addressable_uri::Uri;
use crate::vendor::webpush::{self, LegacyPayload, VapidKey};

pub const PAYLOAD_EXPIRATION_SECONDS: i64 = 24 * 60 * 60;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("invalid Web Push audience")]
    Audience,
    #[error(transparent)]
    WebPush(#[from] webpush::Error),
}

pub struct WebPushRequest<'a> {
    subscription: &'a WebPushSubscription,
    vapid_key: &'a VapidKey,
    contact_email: &'a str,
}

impl<'a> WebPushRequest<'a> {
    pub fn new(
        subscription: &'a WebPushSubscription,
        vapid_key: &'a VapidKey,
        contact_email: &'a str,
    ) -> Self {
        Self {
            subscription,
            vapid_key,
            contact_email,
        }
    }

    pub fn standard(&self) -> bool {
        self.subscription.standard
    }

    pub fn subscription(&self) -> &WebPushSubscription {
        self.subscription
    }

    pub fn legacy(&self) -> bool {
        !self.standard()
    }

    pub fn endpoint(&self) -> &str {
        &self.subscription.endpoint
    }

    pub fn audience(&self) -> Result<String, Error> {
        Uri::parse_str(self.endpoint())
            .map_err(|_| Error::Audience)?
            .normalized_site()
            .ok_or(Error::Audience)
    }

    pub fn legacy_authorization_header(&self, now: DateTime<Utc>) -> Result<String, Error> {
        Ok(self.vapid_key.legacy_authorization_header(
            &self.audience()?,
            self.expires_at(now),
            &self.payload_subject(),
        )?)
    }

    pub fn crypto_key_header(&self) -> String {
        self.vapid_key.crypto_key_header()
    }

    pub fn legacy_encrypt(&self, payload: &[u8]) -> Result<LegacyPayload, Error> {
        Ok(webpush::legacy_encrypt(
            payload,
            &self.subscription.key_p256dh,
            &self.subscription.key_auth,
        )?)
    }

    pub fn standard_authorization_header(&self, now: DateTime<Utc>) -> Result<String, Error> {
        Ok(self.vapid_key.standard_authorization_header(
            &self.audience()?,
            self.expires_at(now),
            &self.payload_subject(),
        )?)
    }

    pub fn standard_encrypt(&self, payload: &[u8]) -> Result<Vec<u8>, Error> {
        Ok(webpush::encrypt(
            payload,
            &self.subscription.key_p256dh,
            &self.subscription.key_auth,
        )?)
    }

    fn expires_at(&self, now: DateTime<Utc>) -> i64 {
        (now + Duration::seconds(PAYLOAD_EXPIRATION_SECONDS)).timestamp()
    }

    fn payload_subject(&self) -> String {
        format!("mailto:{}", self.contact_email)
    }
}
