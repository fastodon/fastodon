use chrono::{DateTime, Utc};
use indexmap::IndexMap;
use serde_json::Value;

use crate::vendor::message_encryptor::RotatingEncryptor;
use crate::vendor::message_verifier::Metadata;

pub const KEY: &str = "_mastodon_session";
pub const SALT: &str = "authenticated encrypted cookie";
pub const PURPOSE: &str = "cookie._mastodon_session";
pub const SAME_SITE: &str = "Lax";
pub const SESSION_ID: &str = "session_id";
pub const MAX_COOKIE_SIZE: usize = 4096;

#[derive(Debug, Clone, Default)]
pub struct Session {
    values: IndexMap<String, Value>,
    loaded: IndexMap<String, Value>,
}

pub fn generate_sid() -> String {
    crate::vendor::secure_random::hex(16)
}

impl Session {
    pub fn load(cookie_header: Option<&str>, secret_key_base: &str, now: DateTime<Utc>) -> Self {
        let values = decode(cookie_header, secret_key_base, now).unwrap_or_default();
        Self {
            loaded: values.clone(),
            values,
        }
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.values.get(key)
    }

    pub fn get_str(&self, key: &str) -> Option<&str> {
        self.values.get(key).and_then(Value::as_str)
    }

    pub fn set(&mut self, key: &str, value: Value) {
        self.values.insert(key.to_owned(), value);
    }

    pub fn delete(&mut self, key: &str) -> Option<Value> {
        self.values.shift_remove(key)
    }

    pub fn clear(&mut self) {
        self.values.clear();
    }

    pub fn id(&self) -> Option<&str> {
        self.get_str(SESSION_ID)
    }

    pub fn ensure_id(&mut self) -> String {
        if let Some(id) = self.id() {
            return id.to_owned();
        }
        let id = generate_sid();
        self.set(SESSION_ID, Value::String(id.clone()));
        id
    }

    pub fn reset(&mut self) {
        self.values.clear();
        let id = generate_sid();
        self.set(SESSION_ID, Value::String(id));
    }

    pub fn reset_preserving_values(&mut self) {
        let previous: Vec<(String, Value)> = self
            .values
            .iter()
            .filter(|(key, _)| key.as_str() != SESSION_ID)
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        self.reset();
        for (key, value) in previous {
            self.values.insert(key, value);
        }
    }

    pub fn changed(&self) -> bool {
        self.values != self.loaded
    }

    pub fn values(&self) -> &IndexMap<String, Value> {
        &self.values
    }

    pub fn to_cookie(
        &mut self,
        secret_key_base: &str,
        secure: bool,
        now: DateTime<Utc>,
    ) -> Option<String> {
        if !self.changed() {
            return None;
        }
        self.ensure_id();
        let dumped = serde_json::to_string(&Value::Object(
            self.values
                .iter()
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect(),
        ))
        .ok()?;
        let encryptor = RotatingEncryptor::for_rails_cookies(secret_key_base, SALT);
        let value = encryptor.encrypt_and_sign(
            &dumped,
            &Metadata {
                purpose: Some(PURPOSE.to_owned()),
                expires_at: None,
                expires_in: None,
            },
            now,
        );
        let escaped = escape(&value);
        if KEY.len() + escaped.len() > MAX_COOKIE_SIZE {
            return None;
        }
        let mut cookie = format!("{KEY}={escaped}; Path=/; HttpOnly; SameSite={SAME_SITE}");
        if secure {
            cookie.push_str("; Secure");
        }
        Some(cookie)
    }
}

fn decode(
    cookie_header: Option<&str>,
    secret_key_base: &str,
    now: DateTime<Utc>,
) -> Option<IndexMap<String, Value>> {
    let raw = cookie_value(cookie_header?, KEY)?;
    let raw = crate::vendor::rack::unescape_strict(raw, true)?;
    let encryptor = RotatingEncryptor::for_rails_cookies(secret_key_base, SALT);
    let dumped = encryptor
        .decrypt_and_verify(&raw, Some(PURPOSE), now)
        .ok()??;
    let Value::Object(object) = serde_json::from_str::<Value>(&dumped).ok()? else {
        return None;
    };
    Some(object.into_iter().collect())
}

pub fn cookie_value<'a>(header: &'a str, name: &str) -> Option<&'a str> {
    header.split(';').find_map(|entry| {
        let (key, value) = entry.trim().split_once('=')?;
        (key == name).then_some(value)
    })
}

pub fn escape(value: &str) -> String {
    let mut output = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            output.push(byte as char);
        } else {
            crate::vendor::hex::push_percent_upper(&mut output, byte);
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    #[test]
    fn a_written_session_cookie_round_trips_through_the_encrypted_jar() {
        let now = Utc::now();
        let mut session = Session::default();
        session.set("warden.user.user.key", serde_json::json!([[7], "hash"]));
        let cookie = session.to_cookie(SECRET, false, now).unwrap();
        assert!(cookie.starts_with("_mastodon_session="));
        assert!(cookie.ends_with("; Path=/; HttpOnly; SameSite=Lax"));

        let header = cookie.split(';').next().unwrap();
        let loaded = Session::load(Some(header), SECRET, now);
        assert_eq!(
            loaded.get("warden.user.user.key"),
            Some(&serde_json::json!([[7], "hash"]))
        );
        assert_eq!(loaded.id().map(str::len), Some(32));
        assert!(!loaded.changed());
        assert!(Session::load(Some(header), "other", now)
            .values()
            .is_empty());
    }
}
