use chrono::{DateTime, Utc};
use openssl::symm::{Cipher, Crypter, Mode};

use crate::vendor::base64;
use crate::vendor::message_verifier::{
    self, Metadata, ENVELOPE_KEY, LEGACY_ENVELOPE_PREFIX, SEPARATOR,
};
use crate::vendor::ruby_json::{self, Node};

pub const KEY_LEN: usize = 32;
pub const AUTH_TAG_LENGTH: usize = 16;
pub const IV_LENGTH: usize = 12;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("ActiveSupport::MessageEncryptor::InvalidMessage")]
    InvalidMessage,
}

#[derive(Debug, Clone)]
pub struct MessageEncryptor {
    secret: Vec<u8>,
}

impl MessageEncryptor {
    pub fn new(secret: Vec<u8>) -> Self {
        Self { secret }
    }

    pub fn for_rails(secret_key_base: &str, salt: &str) -> Self {
        let mut secret = message_verifier::generate_key_sha256(secret_key_base, salt);
        secret.truncate(KEY_LEN);
        Self::new(secret)
    }

    pub fn for_rails_sha1(secret_key_base: &str, salt: &str) -> Self {
        let mut secret = message_verifier::generate_key(secret_key_base, salt);
        secret.truncate(KEY_LEN);
        Self::new(secret)
    }

    pub fn encrypt_and_sign(&self, value: &str, metadata: &Metadata, now: DateTime<Utc>) -> String {
        let payload = serialize_with_metadata(value, metadata, now);
        let mut iv = vec![0_u8; IV_LENGTH];
        openssl::rand::rand_bytes(&mut iv).expect("a random IV");
        let cipher = Cipher::aes_256_gcm();
        let mut crypter =
            Crypter::new(cipher, Mode::Encrypt, &self.secret, Some(&iv)).expect("AES-256-GCM");
        crypter.aad_update(&[]).expect("empty auth data");
        let mut encrypted = vec![0_u8; payload.len() + cipher.block_size()];
        let mut count = crypter
            .update(payload.as_bytes(), &mut encrypted)
            .expect("GCM update");
        count += crypter
            .finalize(&mut encrypted[count..])
            .expect("GCM final");
        encrypted.truncate(count);
        let mut tag = vec![0_u8; AUTH_TAG_LENGTH];
        crypter.get_tag(&mut tag).expect("GCM tag");
        format!(
            "{}{SEPARATOR}{}{SEPARATOR}{}",
            base64::strict_encode64(&encrypted),
            base64::strict_encode64(&iv),
            base64::strict_encode64(&tag)
        )
    }

    pub fn decrypt_and_verify(
        &self,
        message: &str,
        purpose: Option<&str>,
        now: DateTime<Utc>,
    ) -> Result<Option<String>, Error> {
        let payload = self.decrypt(message)?;
        Ok(deserialize_with_metadata(&payload, purpose, now))
    }

    pub fn decrypt(&self, message: &str) -> Result<String, Error> {
        let parts: Vec<&str> = message.split(SEPARATOR).collect();
        let [encrypted, iv, tag] = parts.as_slice() else {
            return Err(Error::InvalidMessage);
        };
        let encrypted = base64::strict_decode64(encrypted).map_err(|_| Error::InvalidMessage)?;
        let iv = base64::strict_decode64(iv).map_err(|_| Error::InvalidMessage)?;
        let tag = base64::strict_decode64(tag).map_err(|_| Error::InvalidMessage)?;
        if tag.len() != AUTH_TAG_LENGTH {
            return Err(Error::InvalidMessage);
        }
        let cipher = Cipher::aes_256_gcm();
        let mut crypter = Crypter::new(cipher, Mode::Decrypt, &self.secret, Some(&iv))
            .map_err(|_| Error::InvalidMessage)?;
        crypter.set_tag(&tag).map_err(|_| Error::InvalidMessage)?;
        crypter.aad_update(&[]).map_err(|_| Error::InvalidMessage)?;
        let mut decrypted = vec![0_u8; encrypted.len() + cipher.block_size()];
        let mut count = crypter
            .update(&encrypted, &mut decrypted)
            .map_err(|_| Error::InvalidMessage)?;
        count += crypter
            .finalize(&mut decrypted[count..])
            .map_err(|_| Error::InvalidMessage)?;
        decrypted.truncate(count);
        String::from_utf8(decrypted).map_err(|_| Error::InvalidMessage)
    }
}

fn serialize_with_metadata(value: &str, metadata: &Metadata, now: DateTime<Utc>) -> String {
    if metadata.is_empty() {
        return value.to_owned();
    }
    let expiry = metadata.expiry(now).map(Node::Str).unwrap_or(Node::Null);
    let purpose = metadata
        .purpose
        .clone()
        .map(Node::Str)
        .unwrap_or(Node::Null);
    let envelope = Node::Object(vec![(
        ENVELOPE_KEY.to_owned(),
        Node::Object(vec![
            (
                "message".to_owned(),
                Node::Str(base64::strict_encode64(value.as_bytes())),
            ),
            ("exp".to_owned(), expiry),
            ("pur".to_owned(), purpose),
        ]),
    )]);
    crate::vendor::active_support_json::encode_node(&envelope)
        .expect("an envelope the encryptor built is always generatable")
}

fn deserialize_with_metadata(
    payload: &str,
    purpose: Option<&str>,
    now: DateTime<Utc>,
) -> Option<String> {
    if !payload.starts_with(LEGACY_ENVELOPE_PREFIX) {
        return (purpose.is_none()).then(|| payload.to_owned());
    }
    let Ok(Node::Object(envelope)) = ruby_json::parse(payload) else {
        return None;
    };
    let Some(Node::Object(hash)) = lookup(&envelope, ENVELOPE_KEY) else {
        return None;
    };
    if let Some(Node::Str(expiry)) = lookup(hash, "exp") {
        let expired = chrono::DateTime::parse_from_rfc3339(expiry)
            .map(|expiry| now >= expiry.with_timezone(&Utc))
            .unwrap_or(true);
        if expired {
            return None;
        }
    }
    let stored = match lookup(hash, "pur") {
        Some(Node::Str(value)) => value.as_str(),
        _ => "",
    };
    if stored != purpose.unwrap_or_default() {
        return None;
    }
    let Some(Node::Str(message)) = lookup(hash, "message") else {
        return None;
    };
    base64::strict_decode64(message)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
}

fn lookup<'a>(object: &'a [(String, Node)], key: &str) -> Option<&'a Node> {
    object
        .iter()
        .find(|(candidate, _)| candidate == key)
        .map(|(_, value)| value)
}

pub struct RotatingEncryptor {
    encryptors: Vec<MessageEncryptor>,
}

impl RotatingEncryptor {
    pub fn for_rails_cookies(secret_key_base: &str, salt: &str) -> Self {
        Self {
            encryptors: vec![
                MessageEncryptor::for_rails(secret_key_base, salt),
                MessageEncryptor::for_rails_sha1(secret_key_base, salt),
            ],
        }
    }

    pub fn primary(&self) -> &MessageEncryptor {
        &self.encryptors[0]
    }

    pub fn encrypt_and_sign(&self, value: &str, metadata: &Metadata, now: DateTime<Utc>) -> String {
        self.primary().encrypt_and_sign(value, metadata, now)
    }

    pub fn decrypt_and_verify(
        &self,
        message: &str,
        purpose: Option<&str>,
        now: DateTime<Utc>,
    ) -> Result<Option<String>, Error> {
        for encryptor in &self.encryptors {
            if let Ok(payload) = encryptor.decrypt(message) {
                return Ok(deserialize_with_metadata(&payload, purpose, now));
            }
        }
        Err(Error::InvalidMessage)
    }
}
