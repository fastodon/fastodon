use crate::vendor::ruby_string::is_blank;
use openssl::symm::{Cipher, Crypter, Mode};
use serde::Deserialize;

pub const KEY_LENGTH: usize = 32;
pub const IV_LENGTH: usize = 12;
pub const AUTH_TAG_LENGTH: usize = 16;

pub const KEY_DERIVATION_ITERATIONS: usize = 65_536;

pub const THRESHOLD_TO_JUSTIFY_COMPRESSION: usize = 140;

pub const ENV_KEYS: [&str; 3] = [
    "ACTIVE_RECORD_ENCRYPTION_DETERMINISTIC_KEY",
    "ACTIVE_RECORD_ENCRYPTION_KEY_DERIVATION_SALT",
    "ACTIVE_RECORD_ENCRYPTION_PRIMARY_KEY",
];

pub const TEST_KEY_SUFFIX: &str = "DO_NOT_USE_IN_PRODUCTION";

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum StartupError {
    #[error("Mastodon requires {0} to be set")]
    Missing(&'static str),
    #[error("{0} contains a test-environment value that cannot be used in production")]
    TestKeyInProduction(&'static str),
    #[error("unable to generate an asset-compilation encryption key")]
    Random,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub primary_key: String,
    pub deterministic_key: String,
    pub key_derivation_salt: String,
}

impl Config {
    pub fn from_env(env: &crate::config::env::Env) -> Option<Config> {
        Some(Config {
            primary_key: crate::config::env::get(env, "ACTIVE_RECORD_ENCRYPTION_PRIMARY_KEY")?
                .to_owned(),
            deterministic_key: crate::config::env::get(
                env,
                "ACTIVE_RECORD_ENCRYPTION_DETERMINISTIC_KEY",
            )?
            .to_owned(),
            key_derivation_salt: crate::config::env::get(
                env,
                "ACTIVE_RECORD_ENCRYPTION_KEY_DERIVATION_SALT",
            )?
            .to_owned(),
        })
    }

    pub fn encryption_key(&self) -> [u8; KEY_LENGTH] {
        derive_key(&self.primary_key, &self.key_derivation_salt)
    }

    pub fn deterministic_key(&self) -> [u8; KEY_LENGTH] {
        derive_key(&self.deterministic_key, &self.key_derivation_salt)
    }
}

pub fn prepare_env(
    env: &mut crate::config::Env,
    rails_env: crate::config::RailsEnv,
) -> Result<Config, StartupError> {
    let dummy = crate::config::env::get(env, "SECRET_KEY_BASE_DUMMY").is_some();
    for key in ENV_KEYS {
        if dummy {
            let mut bytes = [0_u8; 64];
            openssl::rand::rand_bytes(&mut bytes).map_err(|_| StartupError::Random)?;
            env.insert(key.to_owned(), crate::vendor::hex::lower(&bytes));
        }
        let value = crate::config::env::get(env, key).unwrap_or_default();
        if is_blank(value) {
            return Err(StartupError::Missing(key));
        }
        if rails_env.is_production() && value.ends_with(TEST_KEY_SUFFIX) {
            return Err(StartupError::TestKeyInProduction(key));
        }
    }
    Config::from_env(env).ok_or(StartupError::Missing(ENV_KEYS[0]))
}

pub fn derive_key(secret: &str, salt: &str) -> [u8; KEY_LENGTH] {
    crate::vendor::key_generator::generate_key(
        secret.as_bytes(),
        salt.as_bytes(),
        KEY_DERIVATION_ITERATIONS,
        openssl::hash::MessageDigest::sha256(),
        KEY_LENGTH,
    )
    .try_into()
    .expect("derived key has the requested length")
}

#[derive(Debug, Deserialize)]
struct Envelope {
    p: String,
    h: Headers,
}

#[derive(Debug, Deserialize)]
struct Headers {
    iv: String,
    at: String,
    #[serde(default)]
    c: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("not an encrypted message")]
    NotAMessage,
    #[error("malformed encrypted message")]
    Malformed,
    #[error("authentication failed")]
    AuthenticationFailed,
}

pub fn decrypt(value: &str, key: &[u8; KEY_LENGTH]) -> Result<String, Error> {
    let envelope: Envelope = serde_json::from_str(value).map_err(|_| Error::NotAMessage)?;

    let ciphertext = base64_decode(&envelope.p).ok_or(Error::Malformed)?;
    let iv = base64_decode(&envelope.h.iv).ok_or(Error::Malformed)?;
    let tag = base64_decode(&envelope.h.at).ok_or(Error::Malformed)?;
    if iv.len() != IV_LENGTH || tag.len() != AUTH_TAG_LENGTH {
        return Err(Error::Malformed);
    }

    let mut crypter = Crypter::new(Cipher::aes_256_gcm(), Mode::Decrypt, key, Some(&iv))
        .map_err(|_| Error::Malformed)?;
    crypter.set_tag(&tag).map_err(|_| Error::Malformed)?;

    let mut out = vec![0_u8; ciphertext.len() + Cipher::aes_256_gcm().block_size()];
    let mut count = crypter
        .update(&ciphertext, &mut out)
        .map_err(|_| Error::Malformed)?;
    count += crypter
        .finalize(&mut out[count..])
        .map_err(|_| Error::AuthenticationFailed)?;
    out.truncate(count);

    let plaintext = if envelope.h.c { inflate(&out)? } else { out };

    String::from_utf8(plaintext).map_err(|_| Error::Malformed)
}

fn inflate(bytes: &[u8]) -> Result<Vec<u8>, Error> {
    use std::io::Read;
    let mut decoder = flate2::read::ZlibDecoder::new(bytes);
    let mut out = Vec::new();
    decoder
        .read_to_end(&mut out)
        .map_err(|_| Error::Malformed)?;
    Ok(out)
}

fn deflate(bytes: &[u8]) -> Result<Vec<u8>, Error> {
    use std::io::Write;
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(bytes).map_err(|_| Error::Malformed)?;
    encoder.finish().map_err(|_| Error::Malformed)
}

pub fn encrypt(plaintext: &str, key: &[u8; KEY_LENGTH]) -> Result<String, Error> {
    let (payload, compressed) = if plaintext.len() > THRESHOLD_TO_JUSTIFY_COMPRESSION {
        (deflate(plaintext.as_bytes())?, true)
    } else {
        (plaintext.as_bytes().to_vec(), false)
    };

    let mut iv = [0_u8; IV_LENGTH];
    openssl::rand::rand_bytes(&mut iv).map_err(|_| Error::Malformed)?;

    let mut crypter = Crypter::new(Cipher::aes_256_gcm(), Mode::Encrypt, key, Some(&iv))
        .map_err(|_| Error::Malformed)?;
    let mut out = vec![0_u8; payload.len() + Cipher::aes_256_gcm().block_size()];
    let mut count = crypter
        .update(&payload, &mut out)
        .map_err(|_| Error::Malformed)?;
    count += crypter
        .finalize(&mut out[count..])
        .map_err(|_| Error::Malformed)?;
    out.truncate(count);

    let mut tag = [0_u8; AUTH_TAG_LENGTH];
    crypter.get_tag(&mut tag).map_err(|_| Error::Malformed)?;

    let compressed_header = if compressed { r#","c":true"# } else { "" };
    Ok(format!(
        r#"{{"p":"{}","h":{{"iv":"{}","at":"{}"{}}}}}"#,
        crate::vendor::base64::strict_encode64(&out),
        crate::vendor::base64::strict_encode64(&iv),
        crate::vendor::base64::strict_encode64(&tag),
        compressed_header
    ))
}

pub fn decrypt_or_plaintext(value: &str, key: &[u8; KEY_LENGTH]) -> Result<String, Error> {
    match decrypt(value, key) {
        Ok(plaintext) => Ok(plaintext),
        Err(Error::NotAMessage) => Ok(value.to_owned()),
        Err(error) => Err(error),
    }
}

fn base64_decode(value: &str) -> Option<Vec<u8>> {
    crate::vendor::base64::strict_decode64(value).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_PRIMARY_KEY: &str = "test_primary_key_DO_NOT_USE_IN_PRODUCTION";
    const TEST_SALT: &str = "test_salt_DO_NOT_USE_IN_PRODUCTION";
    const TEST_DERIVED_KEY_HEX: &str =
        "480bad5f46852d0e7c762885ce61f13cf22d9061da3b8d00076a921888cd2692";

    fn test_key() -> [u8; KEY_LENGTH] {
        derive_key(TEST_PRIMARY_KEY, TEST_SALT)
    }

    #[test]
    fn the_derived_key_matches_the_measured_one() {
        let hex = crate::vendor::hex::lower(&test_key());
        assert_eq!(hex, TEST_DERIVED_KEY_HEX);
    }

    #[test]
    fn a_message_written_by_ruby_decrypts_here() {
        let message = concat!(
            r#"{"p":"M8w2lNiQYszvkQuVMRSlDj+HAEiddQhS2vDBz832Q4Abhm4d1mp1Rg0/wEgygYvTvuQpjg==","#,
            r#""h":{"iv":"SySVfPXYwJE+RWM9","at":"XiaoWDd0zrqQlm0cLDrhjg=="}}"#
        );
        assert_eq!(
            decrypt(message, &test_key()).unwrap(),
            "JIXT7HS26NI7DYQPMXBGRCODVXPAIMEIQKDU3RF7DBPEJPRBXZJQ"
        );
    }

    #[test]
    fn the_envelope_is_not_base64_wrapped() {
        let encrypted = encrypt("hello", &test_key()).unwrap();
        assert!(encrypted.starts_with(r#"{"p":""#), "{encrypted}");
        assert!(encrypted.contains(r#""h":{"iv":""#));
        assert!(encrypted.ends_with("\"}}"));
    }

    #[test]
    fn a_round_trip_returns_the_input() {
        let key = test_key();
        for plaintext in [
            "",
            "a",
            "JIXT7HS26NI7DYQPMXBGRCODVXPAIMEIQKDU3RF7DBPEJPRBXZJQ",
            "é☃",
        ] {
            let encrypted = encrypt(plaintext, &key).unwrap();
            assert_eq!(decrypt(&encrypted, &key).unwrap(), plaintext);
        }
    }

    #[test]
    fn encryption_is_non_deterministic() {
        let key = test_key();
        let a = encrypt("same", &key).unwrap();
        let b = encrypt("same", &key).unwrap();
        assert_ne!(a, b);
        assert_eq!(decrypt(&a, &key).unwrap(), decrypt(&b, &key).unwrap());
    }

    #[test]
    fn a_wrong_key_fails_authentication() {
        let encrypted = encrypt("secret", &test_key()).unwrap();
        let wrong = derive_key("another_primary_key", TEST_SALT);
        assert_eq!(
            decrypt(&encrypted, &wrong),
            Err(Error::AuthenticationFailed)
        );
    }

    #[test]
    fn a_tampered_message_fails_authentication() {
        let key = test_key();
        let encrypted = encrypt("secret", &key).unwrap();
        let envelope: serde_json::Value = serde_json::from_str(&encrypted).unwrap();
        let mut bytes = base64_decode(envelope["p"].as_str().unwrap()).unwrap();
        bytes[0] ^= 0xff;
        let tampered = format!(
            r#"{{"p":"{}","h":{{"iv":"{}","at":"{}"}}}}"#,
            crate::vendor::base64::strict_encode64(&bytes),
            envelope["h"]["iv"].as_str().unwrap(),
            envelope["h"]["at"].as_str().unwrap()
        );
        assert_eq!(decrypt(&tampered, &key), Err(Error::AuthenticationFailed));
    }

    #[test]
    fn an_unencrypted_value_reads_through() {
        let key = test_key();
        assert_eq!(decrypt("JIXT7HS2", &key), Err(Error::NotAMessage));
        assert_eq!(decrypt_or_plaintext("JIXT7HS2", &key).unwrap(), "JIXT7HS2");
        let encrypted = encrypt("secret", &key).unwrap();
        assert_eq!(decrypt_or_plaintext(&encrypted, &key).unwrap(), "secret");
    }

    #[test]
    fn the_compression_threshold_is_exact() {
        let key = test_key();

        let at_threshold = "x".repeat(THRESHOLD_TO_JUSTIFY_COMPRESSION);
        let message = encrypt(&at_threshold, &key).unwrap();
        assert!(
            !message.contains(r#""c":true"#),
            "140 bytes is not compressed"
        );
        assert_eq!(decrypt(&message, &key).unwrap(), at_threshold);

        let over_threshold = "x".repeat(THRESHOLD_TO_JUSTIFY_COMPRESSION + 1);
        let message = encrypt(&over_threshold, &key).unwrap();
        assert!(message.contains(r#""c":true"#), "141 bytes IS compressed");
        assert_eq!(decrypt(&message, &key).unwrap(), over_threshold);
    }

    #[test]
    fn the_threshold_counts_bytes_not_characters() {
        let key = test_key();
        let value = "é".repeat(71);
        assert_eq!(value.chars().count(), 71);
        assert_eq!(value.len(), 142);

        let message = encrypt(&value, &key).unwrap();
        assert!(
            message.contains(r#""c":true"#),
            "142 BYTES is over the threshold"
        );
        assert_eq!(decrypt(&message, &key).unwrap(), value);
    }

    #[test]
    fn the_deterministic_key_is_a_different_key() {
        let config = Config {
            primary_key: TEST_PRIMARY_KEY.to_owned(),
            deterministic_key: "test_deterministic_key".to_owned(),
            key_derivation_salt: TEST_SALT.to_owned(),
        };
        assert_ne!(config.encryption_key(), config.deterministic_key());
    }

    #[test]
    fn startup_requires_every_key_and_rejects_test_keys_in_production() {
        let mut missing = crate::config::Env::new();
        assert_eq!(
            prepare_env(&mut missing, crate::config::RailsEnv::Test),
            Err(StartupError::Missing(ENV_KEYS[0]))
        );
        let mut production = ENV_KEYS
            .into_iter()
            .map(|key| (key.to_owned(), format!("value_{TEST_KEY_SUFFIX}")))
            .collect();
        assert_eq!(
            prepare_env(&mut production, crate::config::RailsEnv::Production),
            Err(StartupError::TestKeyInProduction(ENV_KEYS[0]))
        );
    }

    #[test]
    fn dummy_asset_compilation_generates_all_three_keys() {
        let mut env = [("SECRET_KEY_BASE_DUMMY".to_owned(), String::new())]
            .into_iter()
            .collect();
        let config = prepare_env(&mut env, crate::config::RailsEnv::Production).unwrap();
        for value in [
            config.primary_key,
            config.deterministic_key,
            config.key_derivation_salt,
        ] {
            assert_eq!(value.len(), 128);
            assert!(value.bytes().all(|byte| byte.is_ascii_hexdigit()));
        }
    }

    #[test]
    fn a_missing_key_is_not_defaulted() {
        let mut env = crate::config::env::Env::new();
        assert_eq!(Config::from_env(&env), None);
        env.insert(
            "ACTIVE_RECORD_ENCRYPTION_PRIMARY_KEY".into(),
            TEST_PRIMARY_KEY.into(),
        );
        assert_eq!(Config::from_env(&env), None, "still two short");
        env.insert(
            "ACTIVE_RECORD_ENCRYPTION_DETERMINISTIC_KEY".into(),
            "d".into(),
        );
        env.insert(
            "ACTIVE_RECORD_ENCRYPTION_KEY_DERIVATION_SALT".into(),
            TEST_SALT.into(),
        );
        assert!(Config::from_env(&env).is_some());
    }
}
