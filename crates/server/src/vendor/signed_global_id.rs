use chrono::{DateTime, Months, Utc};

use super::message_verifier::{self, MessageVerifier, Metadata};
use super::ruby_json::Node;

pub const KEY_SALT: &str = "signed_global_ids";
pub const DEFAULT_APP: &str = "mastodon";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlobalId {
    pub app: String,
    pub model: String,
    pub id: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Verifier(#[from] message_verifier::Error),
    #[error("invalid Global ID")]
    InvalidGlobalId,
}

pub fn generate(
    secret_key_base: &str,
    model: &str,
    id: i64,
    purpose: &str,
    now: DateTime<Utc>,
) -> String {
    let expires_at = now
        .checked_add_months(Months::new(1))
        .expect("one month from a valid timestamp");
    generate_at(secret_key_base, model, id, purpose, expires_at, now)
}

pub fn generate_at(
    secret_key_base: &str,
    model: &str,
    id: i64,
    purpose: &str,
    expires_at: DateTime<Utc>,
    now: DateTime<Utc>,
) -> String {
    let verifier = verifier(secret_key_base);
    verifier.generate_urlsafe_with(
        &Node::Str(format!("gid://{DEFAULT_APP}/{model}/{id}")),
        &Metadata {
            purpose: Some(purpose.to_owned()),
            expires_at: Some(expires_at),
            expires_in: None,
        },
        now,
    )
}

pub fn locate(
    secret_key_base: &str,
    signed: &str,
    purpose: &str,
    now: DateTime<Utc>,
) -> Result<Option<GlobalId>, Error> {
    let Some(Node::Str(gid)) =
        verifier(secret_key_base).verified_with(signed, Some(purpose), now)?
    else {
        return Ok(None);
    };
    parse(&gid).map(Some)
}

fn verifier(secret_key_base: &str) -> MessageVerifier {
    MessageVerifier::new(message_verifier::generate_key(secret_key_base, KEY_SALT))
}

fn parse(value: &str) -> Result<GlobalId, Error> {
    let rest = value.strip_prefix("gid://").ok_or(Error::InvalidGlobalId)?;
    let mut parts = rest.split('/');
    let app = parts.next().filter(|value| !value.is_empty());
    let model = parts.next().filter(|value| !value.is_empty());
    let id = parts.next().and_then(|value| value.parse::<i64>().ok());
    if parts.next().is_some() {
        return Err(Error::InvalidGlobalId);
    }
    match (app, model, id) {
        (Some(app), Some(model), Some(id)) => Ok(GlobalId {
            app: app.to_owned(),
            model: model.to_owned(),
            id,
        }),
        _ => Err(Error::InvalidGlobalId),
    }
}
