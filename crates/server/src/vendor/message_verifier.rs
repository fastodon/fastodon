use chrono::{DateTime, SecondsFormat, Utc};
use openssl::hash::MessageDigest;
use openssl::pkey::PKey;
use openssl::sign::Signer;

use crate::vendor::base64;
use crate::vendor::ruby_json::{self, Node};
use crate::vendor::ruby_marshal;

pub const SEPARATOR: &str = "--";
pub const KEY_ITERATIONS: usize = 1000;
pub const KEY_SIZE: usize = 64;
pub const DIGEST_LENGTH_IN_HEX: usize = 40;
pub const ENVELOPE_KEY: &str = "_rails";
pub const LEGACY_ENVELOPE_PREFIX: &str = "{\"_rails\":{\"message\":";

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("ActiveSupport::MessageVerifier::InvalidSignature")]
    InvalidSignature,
    #[error("{0}")]
    Serialization(String),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Metadata {
    pub purpose: Option<String>,
    pub expires_at: Option<DateTime<Utc>>,
    pub expires_in: Option<i64>,
}

impl Metadata {
    pub fn is_empty(&self) -> bool {
        self.purpose.is_none() && self.expires_at.is_none() && self.expires_in.is_none()
    }

    pub fn expiry(&self, now: DateTime<Utc>) -> Option<String> {
        let expiry = match (self.expires_at, self.expires_in) {
            (Some(at), _) => Some(at),
            (None, Some(seconds)) => Some(now + chrono::Duration::seconds(seconds)),
            (None, None) => None,
        };
        expiry.map(|expiry| expiry.to_rfc3339_opts(SecondsFormat::Millis, true))
    }
}

pub fn generate_key(secret_key_base: &str, salt: &str) -> Vec<u8> {
    generate_key_with_digest(secret_key_base, salt, MessageDigest::sha1())
}

pub fn generate_key_sha256(secret_key_base: &str, salt: &str) -> Vec<u8> {
    generate_key_with_digest(secret_key_base, salt, MessageDigest::sha256())
}

fn generate_key_with_digest(secret_key_base: &str, salt: &str, digest: MessageDigest) -> Vec<u8> {
    crate::vendor::key_generator::generate_key(
        secret_key_base.as_bytes(),
        salt.as_bytes(),
        KEY_ITERATIONS,
        digest,
        KEY_SIZE,
    )
}

#[derive(Debug, Clone)]
pub struct MessageVerifier {
    secret: Vec<u8>,
}

impl MessageVerifier {
    pub fn new(secret: Vec<u8>) -> Self {
        Self { secret }
    }

    pub fn for_rails(secret_key_base: &str, verifier_name: &str) -> Self {
        Self::new(generate_key(secret_key_base, verifier_name))
    }

    pub fn for_rails_sha256(secret_key_base: &str, verifier_name: &str) -> Self {
        Self::new(generate_key_sha256(secret_key_base, verifier_name))
    }

    pub fn generate_digest(&self, data: &str) -> String {
        let key = PKey::hmac(&self.secret).expect("an HMAC key");
        let mut signer = Signer::new(MessageDigest::sha1(), &key).expect("SHA-1 is available");
        signer.update(data.as_bytes()).expect("HMAC update");
        crate::vendor::hex::lower(&signer.sign_to_vec().expect("HMAC finalize"))
    }

    pub fn generate(&self, value: &Node) -> String {
        self.generate_with(value, &Metadata::default(), Utc::now())
    }

    pub fn generate_string(&self, value: &str) -> String {
        self.generate(&Node::Str(value.to_owned()))
    }

    pub fn generate_with(&self, value: &Node, metadata: &Metadata, now: DateTime<Utc>) -> String {
        let payload = serialize_with_metadata(value, metadata, now);
        let encoded = base64::strict_encode64(payload.as_bytes());
        let digest = self.generate_digest(&encoded);
        format!("{encoded}{SEPARATOR}{digest}")
    }

    pub fn generate_urlsafe_with(
        &self,
        value: &Node,
        metadata: &Metadata,
        now: DateTime<Utc>,
    ) -> String {
        let payload = serialize_with_metadata(value, metadata, now);
        let encoded = base64::urlsafe_encode64(payload.as_bytes(), true);
        let digest = self.generate_digest(&encoded);
        format!("{encoded}{SEPARATOR}{digest}")
    }

    pub fn is_valid_message(&self, message: &str) -> bool {
        self.extract_encoded(message).is_some()
    }

    pub fn verified(&self, message: &str) -> Result<Option<Node>, Error> {
        self.verified_with(message, None, Utc::now())
    }

    pub fn verified_with(
        &self,
        message: &str,
        purpose: Option<&str>,
        now: DateTime<Utc>,
    ) -> Result<Option<Node>, Error> {
        let Some(encoded) = self.extract_encoded(message) else {
            return Ok(None);
        };
        let Some(decoded) = decode(&encoded) else {
            return Ok(None);
        };
        match deserialize_with_metadata(&decoded, purpose, now) {
            Ok(node) => Ok(node),
            Err(Content::Rejected) => Ok(None),
            Err(Content::Serialization(message)) => Err(Error::Serialization(message)),
        }
    }

    pub fn verify(&self, message: &str) -> Result<Node, Error> {
        self.verify_with(message, None, Utc::now())
    }

    pub fn verify_with(
        &self,
        message: &str,
        purpose: Option<&str>,
        now: DateTime<Utc>,
    ) -> Result<Node, Error> {
        self.verified_with(message, purpose, now)?
            .ok_or(Error::InvalidSignature)
    }

    fn extract_encoded(&self, signed: &str) -> Option<String> {
        let characters: Vec<char> = signed.chars().collect();
        let separator_length = SEPARATOR.chars().count();
        let index = characters
            .len()
            .checked_sub(DIGEST_LENGTH_IN_HEX + separator_length)?;
        if characters[index..index + separator_length]
            .iter()
            .collect::<String>()
            != SEPARATOR
        {
            return None;
        }

        let encoded: String = characters[..index].iter().collect();
        let digest: String = characters[index + separator_length..].iter().collect();

        if encoded.is_empty() || digest.is_empty() {
            return None;
        }
        if !constant_time_eq(&digest, &self.generate_digest(&encoded)) {
            return None;
        }
        Some(encoded)
    }
}

fn constant_time_eq(left: &str, right: &str) -> bool {
    let left = openssl::sha::sha256(left.as_bytes());
    let right = openssl::sha::sha256(right.as_bytes());
    openssl::memcmp::eq(&left, &right)
}

fn decode(encoded: &str) -> Option<Vec<u8>> {
    base64::strict_decode64(encoded)
        .or_else(|_| base64::urlsafe_decode64(encoded))
        .ok()
}

fn serialize_with_metadata(value: &Node, metadata: &Metadata, now: DateTime<Utc>) -> String {
    if metadata.is_empty() {
        return serialize(value);
    }

    let mut envelope = vec![("data".to_owned(), value.clone())];
    if let Some(expiry) = metadata.expiry(now) {
        envelope.push(("exp".to_owned(), Node::Str(expiry)));
    }
    if let Some(purpose) = &metadata.purpose {
        envelope.push(("pur".to_owned(), Node::Str(purpose.clone())));
    }
    serialize(&Node::Object(vec![(
        ENVELOPE_KEY.to_owned(),
        Node::Object(envelope),
    )]))
}

fn serialize(value: &Node) -> String {
    crate::vendor::active_support_json::encode_node(value)
        .expect("a Node the verifier built is always generatable")
}

enum Content {
    Rejected,
    Serialization(String),
}

fn deserialize_with_metadata(
    payload: &[u8],
    purpose: Option<&str>,
    now: DateTime<Utc>,
) -> Result<Option<Node>, Content> {
    if payload.starts_with(LEGACY_ENVELOPE_PREFIX.as_bytes()) {
        let text = std::str::from_utf8(payload).map_err(|_| Content::Rejected)?;
        let envelope = ruby_json::parse(text).map_err(|_| Content::Rejected)?;
        let Some(hash) = envelope_entries(&envelope) else {
            return Err(Content::Rejected);
        };
        let extracted = extract_from_envelope(hash, purpose, now)?;
        let Some(Node::Str(inner)) = extracted else {
            return Err(Content::Rejected);
        };
        let bytes = base64::strict_decode64(&inner).map_err(|_| Content::Rejected)?;
        return deserialize(&bytes).map(Some);
    }

    let deserialized = deserialize(payload)?;

    match envelope_entries(&deserialized) {
        Some(hash) => {
            extract_from_envelope(hash, purpose, now).map(|data| Some(data.unwrap_or(Node::Null)))
        }
        None if purpose.is_none() => Ok(Some(deserialized)),
        None => Err(Content::Rejected),
    }
}

fn envelope_entries(node: &Node) -> Option<&Vec<(String, Node)>> {
    let Node::Object(entries) = node else {
        return None;
    };
    match entries.iter().find(|(key, _)| key == ENVELOPE_KEY) {
        Some((_, Node::Object(inner))) => Some(inner),
        Some(_) => None,
        None => None,
    }
}

fn extract_from_envelope(
    hash: &[(String, Node)],
    purpose: Option<&str>,
    now: DateTime<Utc>,
) -> Result<Option<Node>, Content> {
    let lookup = |name: &str| hash.iter().find(|(key, _)| key == name).map(|(_, v)| v);

    if let Some(expiry) = lookup("exp").filter(|node| !matches!(node, Node::Null)) {
        let Node::Str(expiry) = expiry else {
            return Err(Content::Rejected);
        };
        let Ok(expires_at) = DateTime::parse_from_rfc3339(expiry) else {
            return Err(Content::Rejected);
        };
        if now >= expires_at.with_timezone(&Utc) {
            return Err(Content::Rejected);
        }
    }

    let stored_purpose = match lookup("pur") {
        Some(Node::Str(value)) => value.clone(),
        Some(Node::Null) | None => String::new(),
        Some(_) => return Err(Content::Rejected),
    };
    if stored_purpose != purpose.unwrap_or_default() {
        return Err(Content::Rejected);
    }

    // `hash.key?("data") ? hash["data"] : hash["message"]`: the dual-serialized envelope keeps
    // its value under "message".
    Ok(lookup("data").or_else(|| lookup("message")).cloned())
}

fn deserialize(payload: &[u8]) -> Result<Node, Content> {
    if is_message_pack(payload) {
        return Err(Content::Serialization(
            "Unsupported serialization format".to_owned(),
        ));
    }
    if ruby_marshal::is_dumped(payload) {
        return ruby_marshal::load(payload)
            .map_err(|error| Content::Serialization(error.to_string()));
    }
    let text =
        std::str::from_utf8(payload).map_err(|error| Content::Serialization(error.to_string()))?;
    ruby_json::parse(text).map_err(|error| Content::Serialization(error.to_string()))
}

fn is_message_pack(payload: &[u8]) -> bool {
    matches!(payload.first(), Some(0xc1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn verifier() -> MessageVerifier {
        MessageVerifier::for_rails(&"0123456789abcdef".repeat(8), "async_refreshes")
    }

    #[test]
    fn a_generated_message_round_trips() {
        let verifier = verifier();
        let message = verifier.generate_string("wrapstodon:123:2025");
        assert_eq!(
            message,
            "IndyYXBzdG9kb246MTIzOjIwMjUi--f60051d39ab5c1542457a9f7ccc11dc00de32aee"
        );
        assert!(verifier.is_valid_message(&message));
        assert_eq!(
            verifier.verify(&message),
            Ok(Node::Str("wrapstodon:123:2025".to_owned()))
        );
    }

    #[test]
    fn a_message_with_no_separator_is_refused_without_indexing_past_the_end() {
        let verifier = verifier();
        for message in ["", "-", "--", "x", &"a".repeat(41)] {
            assert!(!verifier.is_valid_message(message));
            assert_eq!(verifier.verify(message), Err(Error::InvalidSignature));
        }
    }

    #[test]
    fn an_empty_body_or_digest_is_refused_even_with_a_separator() {
        let verifier = verifier();
        let digest = verifier.generate_digest("");
        assert!(!verifier.is_valid_message(&format!("--{digest}")));
    }

    #[test]
    fn a_url_safe_body_verifies_because_decode_flips_the_alphabet() {
        let verifier = verifier();
        let value = Node::Str("wrapstodon:1:2025".to_owned());
        let strict = base64::strict_encode64(serialize(&value).as_bytes());
        let url_safe = base64::urlsafe_encode64(serialize(&value).as_bytes(), false);
        assert_ne!(strict, url_safe);

        let digest = verifier.generate_digest(&url_safe);
        assert_eq!(verifier.verify(&format!("{url_safe}--{digest}")), Ok(value));
    }

    #[test]
    fn the_expiry_is_rendered_as_iso8601_with_milliseconds() {
        let metadata = Metadata {
            expires_at: Some(
                DateTime::parse_from_rfc3339("2999-01-01T00:00:00Z")
                    .unwrap()
                    .with_timezone(&Utc),
            ),
            ..Metadata::default()
        };
        assert_eq!(
            metadata.expiry(Utc::now()).as_deref(),
            Some("2999-01-01T00:00:00.000Z")
        );

        let relative = Metadata {
            expires_in: Some(3600),
            ..Metadata::default()
        };
        let now = DateTime::parse_from_rfc3339("2020-01-01T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        assert_eq!(
            relative.expiry(now).as_deref(),
            Some("2020-01-01T01:00:00.000Z")
        );
    }

    #[test]
    fn a_message_pack_payload_is_refused_rather_than_guessed() {
        assert!(matches!(
            deserialize(&[0xc1, 0x00]),
            Err(Content::Serialization(_))
        ));
    }
}
