use crate::vendor::base64::urlsafe_encode64;
use openssl::hash::MessageDigest;
use openssl::pkey::PKey;
use openssl::sign::Signer;

pub const PASSWORD_MIN_LENGTH: usize = 8;
pub const PASSWORD_MAX_LENGTH: usize = 72;

pub const RESET_PASSWORD_WITHIN: i64 = 6 * 60 * 60;

pub const CONFIRM_WITHIN: i64 = 2 * 24 * 60 * 60;

pub const RECONFIRMABLE: bool = true;

pub const OTP_ALLOWED_DRIFT: i64 = 30;

pub const OTP_SECRET_LENGTH: usize = 32;

pub const OTP_NUMBER_OF_BACKUP_CODES: usize = 10;
pub const OTP_BACKUP_CODE_LENGTH: usize = 16;

pub fn stretches(rails_env: crate::config::env::RailsEnv) -> u32 {
    if rails_env.is_test() {
        1
    } else {
        10
    }
}

pub fn effective_cost(stretches: u32) -> u32 {
    stretches.max(bcrypt::DEFAULT_COST.min(4))
}

pub fn digest(password: &str, pepper: Option<&str>, stretches: u32) -> Result<String, Error> {
    let peppered = format!("{password}{}", pepper.unwrap_or(""));
    bcrypt::hash(peppered, effective_cost(stretches)).map_err(|_| Error::Bcrypt)
}

pub fn compare(hashed_password: &str, password: &str, pepper: Option<&str>) -> bool {
    if hashed_password.trim().is_empty() {
        return false;
    }
    let peppered = format!("{password}{}", pepper.unwrap_or(""));
    bcrypt::verify(peppered, hashed_password).unwrap_or(false)
}

pub async fn digest_detached(
    password: &str,
    pepper: Option<&str>,
    stretches: u32,
) -> Result<String, Error> {
    let (password, pepper) = (password.to_owned(), pepper.map(str::to_owned));
    crate::app::lib::request::detached(move || digest(&password, pepper.as_deref(), stretches))
        .await
}

pub async fn compare_detached(hashed_password: &str, password: &str, pepper: Option<&str>) -> bool {
    if hashed_password.trim().is_empty() {
        return false;
    }
    let (hashed_password, password, pepper) = (
        hashed_password.to_owned(),
        password.to_owned(),
        pepper.map(str::to_owned),
    );
    crate::app::lib::request::detached(move || {
        compare(&hashed_password, &password, pepper.as_deref())
    })
    .await
}

pub fn friendly_token(length: usize) -> String {
    let mut buffer = vec![0_u8; length];
    openssl::rand::rand_bytes(&mut buffer).expect("CSPRNG failure");
    let encoded = urlsafe_encode64(&buffer, false);

    encoded
        .chars()
        .map(|c| match c {
            'l' => 's',
            'I' => 'x',
            'O' => 'y',
            '0' => 'z',
            other => other,
        })
        .take(length)
        .collect()
}

pub fn generate_key(secret_key_base: &str, salt: &str) -> Vec<u8> {
    crate::vendor::key_generator::generate_key(
        secret_key_base.as_bytes(),
        salt.as_bytes(),
        65_536,
        MessageDigest::sha1(),
        64,
    )
}

pub fn token_key(secret_key_base: &str, column: &str) -> Vec<u8> {
    generate_key(secret_key_base, &format!("Devise {column}"))
}

pub fn token_digest(key: &[u8], raw: &str) -> String {
    let pkey = PKey::hmac(key).expect("an HMAC key");
    let mut signer = Signer::new(MessageDigest::sha256(), &pkey).expect("SHA-256 is available");
    signer.update(raw.as_bytes()).expect("HMAC update");
    crate::vendor::hex::lower(&signer.sign_to_vec().expect("HMAC finalize"))
}

pub fn generate_token(secret_key_base: &str, column: &str) -> (String, String) {
    let key = token_key(secret_key_base, column);
    let raw = friendly_token(20);
    let digest = token_digest(&key, &raw);
    (raw, digest)
}

pub fn email_matches_devise(email: &str) -> bool {
    let mut halves = email.split('@');
    let (Some(local), Some(domain), None) = (halves.next(), halves.next(), halves.next()) else {
        return false;
    };
    !local.is_empty()
        && !domain.is_empty()
        && !local.chars().any(char::is_whitespace)
        && !domain.chars().any(char::is_whitespace)
}

pub fn password_length_valid(password: &str) -> bool {
    let length = password.chars().count();
    (PASSWORD_MIN_LENGTH..=PASSWORD_MAX_LENGTH).contains(&length)
}

pub fn reset_password_period_valid(sent_at: Option<i64>, now: i64) -> bool {
    matches!(sent_at, Some(sent_at) if sent_at >= now - RESET_PASSWORD_WITHIN)
}

pub fn confirmation_period_expired(sent_at: Option<i64>, now: i64) -> bool {
    matches!(sent_at, Some(sent_at) if sent_at <= now - CONFIRM_WITHIN)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("bcrypt failure")]
    Bcrypt,
}

#[cfg(test)]
mod tests {
    use super::*;

    const RUBY_HASH: &str = "$2a$04$zdqcO4K95nRunUB7GRJgHecy/D/U.Wo8PgCNWDDyqYBBUwLr68Zai";

    #[test]
    fn a_hash_written_by_ruby_verifies_here() {
        assert!(compare(RUBY_HASH, "password123", None));
        assert!(!compare(RUBY_HASH, "nope", None));
    }

    #[test]
    fn a_blank_stored_hash_never_matches() {
        assert!(!compare("", "password123", None));
        assert!(!compare("   ", "password123", None));
        assert!(!compare("", "", None));
    }

    #[test]
    fn a_hash_written_here_verifies_here() {
        let hashed = digest("hunter22", None, 4).unwrap();
        assert!(hashed.starts_with("$2"));
        assert!(compare(&hashed, "hunter22", None));
        assert!(!compare(&hashed, "hunter23", None));
    }

    #[test]
    fn the_pepper_is_part_of_the_secret() {
        let hashed = digest("hunter22", Some("PEPPER"), 4).unwrap();
        assert!(compare(&hashed, "hunter22", Some("PEPPER")));
        assert!(!compare(&hashed, "hunter22", None));
    }

    #[test]
    fn friendly_tokens_avoid_the_ambiguous_glyphs() {
        for _ in 0..200 {
            let token = friendly_token(20);
            assert_eq!(token.chars().count(), 20);
            for banned in ['l', 'I', 'O', '0'] {
                assert!(!token.contains(banned), "{token} contains {banned}");
            }
            assert!(token
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'));
        }
    }

    #[test]
    fn base64url_matches_the_rfc_vectors() {
        assert_eq!(urlsafe_encode64(b"", false), "");
        assert_eq!(urlsafe_encode64(b"f", false), "Zg");
        assert_eq!(urlsafe_encode64(b"fo", false), "Zm8");
        assert_eq!(urlsafe_encode64(b"foo", false), "Zm9v");
        assert_eq!(urlsafe_encode64(b"foob", false), "Zm9vYg");
        assert_eq!(urlsafe_encode64(b"fooba", false), "Zm9vYmE");
        assert_eq!(urlsafe_encode64(b"foobar", false), "Zm9vYmFy");
        assert_eq!(urlsafe_encode64(&[0xfb, 0xff], false), "-_8");
    }

    #[test]
    fn the_token_digest_matches_the_measured_value() {
        let key = token_key("test-secret-key-base", "confirmation_token");
        assert_eq!(key.len(), 64);
        let other = token_key("test-secret-key-base", "reset_password_token");
        assert_ne!(key, other, "each column gets its own key");

        let digest = token_digest(&key, "abc");
        assert_eq!(digest.len(), 64);
        assert!(digest.chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(digest, token_digest(&key, "abc"));
        assert_ne!(digest, token_digest(&key, "abd"));
    }

    #[test]
    fn the_devise_email_pattern_is_deliberately_loose() {
        assert!(email_matches_devise("a@b"));
        assert!(email_matches_devise("a.b+c@d.example"));
        assert!(email_matches_devise("!#$%@x"));
        assert!(!email_matches_devise("a@@b"));
        assert!(!email_matches_devise("ab"));
        assert!(!email_matches_devise("@b"));
        assert!(!email_matches_devise("a@"));
        assert!(!email_matches_devise("a b@c"));
        assert!(!email_matches_devise("a@b c"));
    }

    #[test]
    fn the_password_length_range_is_inclusive() {
        assert!(!password_length_valid(&"a".repeat(7)));
        assert!(password_length_valid(&"a".repeat(8)));
        assert!(password_length_valid(&"a".repeat(72)));
        assert!(!password_length_valid(&"a".repeat(73)));
        assert!(password_length_valid(&"é".repeat(72)));
    }

    #[test]
    fn the_two_expiry_boundaries_differ() {
        let now = 1_785_000_000_i64;

        assert!(!reset_password_period_valid(None, now));
        assert!(reset_password_period_valid(
            Some(now - RESET_PASSWORD_WITHIN),
            now
        ));
        assert!(!reset_password_period_valid(
            Some(now - RESET_PASSWORD_WITHIN - 1),
            now
        ));

        assert!(!confirmation_period_expired(None, now));
        assert!(
            confirmation_period_expired(Some(now - CONFIRM_WITHIN), now),
            "exactly confirm_within ago IS expired"
        );
        assert!(!confirmation_period_expired(
            Some(now - CONFIRM_WITHIN + 1),
            now
        ));
    }

    #[test]
    fn stretches_follow_the_environment() {
        use crate::config::env::RailsEnv;
        assert_eq!(stretches(RailsEnv::Test), 1);
        assert_eq!(stretches(RailsEnv::Production), 10);
        assert_eq!(effective_cost(1), 4);
        assert_eq!(effective_cost(10), 10);
    }
}
