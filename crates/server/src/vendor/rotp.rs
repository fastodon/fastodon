use openssl::hash::MessageDigest;
use openssl::pkey::PKey;
use openssl::sign::Signer;

pub const DIGITS: u32 = 6;
pub const INTERVAL: i64 = 30;

pub fn base32_decode(secret: &str) -> Option<Vec<u8>> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

    let mut bits = 0_u32;
    let mut accumulated = 0_u32;
    let mut out = Vec::new();
    for character in secret.chars() {
        if character == '=' {
            continue;
        }
        let upper = character.to_ascii_uppercase() as u8;
        let value = ALPHABET.iter().position(|&c| c == upper)? as u32;
        accumulated = (accumulated << 5) | value;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push((accumulated >> bits) as u8);
            accumulated &= (1 << bits) - 1;
        }
    }
    Some(out)
}

pub fn hotp(key: &[u8], counter: u64, digits: u32) -> Option<String> {
    let pkey = PKey::hmac(key).ok()?;
    let mut signer = Signer::new(MessageDigest::sha1(), &pkey).ok()?;
    signer.update(&counter.to_be_bytes()).ok()?;
    let hmac = signer.sign_to_vec().ok()?;

    let offset = (hmac[hmac.len() - 1] & 0x0f) as usize;
    let binary = u32::from_be_bytes([
        hmac[offset] & 0x7f,
        hmac[offset + 1],
        hmac[offset + 2],
        hmac[offset + 3],
    ]);
    let modulus = 10_u32.checked_pow(digits)?;
    Some(format!(
        "{:0width$}",
        binary % modulus,
        width = digits as usize
    ))
}

pub fn totp_at(secret: &str, epoch_seconds: i64) -> Option<String> {
    let key = base32_decode(secret)?;
    let counter = (epoch_seconds / INTERVAL) as u64;
    hotp(&key, counter, DIGITS)
}

pub fn totp_verify(
    secret: &str,
    code: &str,
    at_epoch_seconds: i64,
    drift_behind: i64,
    drift_ahead: i64,
    after_epoch_seconds: Option<i64>,
) -> Option<i64> {
    let key = base32_decode(secret)?;

    let mut start = (at_epoch_seconds - drift_behind) / INTERVAL;
    let end = (at_epoch_seconds + drift_ahead) / INTERVAL;

    if let Some(after) = after_epoch_seconds {
        start = start.max(after / INTERVAL + 1);
    }

    for step in start..=end {
        let candidate = hotp(&key, step as u64, DIGITS)?;
        if constant_time_eq(candidate.as_bytes(), code.as_bytes()) {
            return Some(step * INTERVAL);
        }
    }
    None
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0_u8;
    for (left, right) in a.iter().zip(b.iter()) {
        diff |= left ^ right;
    }
    diff == 0
}

pub fn base32_random(length: usize) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let mut buffer = vec![0_u8; length];
    openssl::rand::rand_bytes(&mut buffer).expect("CSPRNG failure");
    buffer
        .iter()
        .map(|byte| ALPHABET[(*byte % 32) as usize] as char)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rfc_4226_vectors_pass() {
        let secret = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";
        let key = base32_decode(secret).unwrap();
        assert_eq!(key, b"12345678901234567890");

        for (counter, expected) in [
            (0_u64, "755224"),
            (1, "287082"),
            (2, "359152"),
            (3, "969429"),
            (4, "338314"),
            (5, "254676"),
            (6, "287922"),
            (7, "162583"),
            (8, "399871"),
            (9, "520489"),
        ] {
            assert_eq!(
                hotp(&key, counter, 6).unwrap(),
                expected,
                "counter {counter}"
            );
        }
    }

    #[test]
    fn base32_decoding_is_lenient_about_case_and_padding() {
        assert_eq!(
            base32_decode("gezdgnbvgy3tqojq"),
            base32_decode("GEZDGNBVGY3TQOJQ")
        );
        assert_eq!(
            base32_decode("GEZDGNBVGY3TQOJQ===="),
            base32_decode("GEZDGNBVGY3TQOJQ")
        );
        assert_eq!(base32_decode("not base32!"), None);
        assert_eq!(base32_decode("189"), None);
    }

    #[test]
    fn codes_are_zero_padded_strings() {
        let key = base32_decode("GEZDGNBVGY3TQOJQ").unwrap();
        for counter in 0..2_000_u64 {
            let code = hotp(&key, counter, 6).unwrap();
            assert_eq!(code.len(), 6);
            assert!(code.chars().all(|c| c.is_ascii_digit()));
        }
    }

    #[test]
    fn verification_accepts_the_drift_window_and_reports_the_step() {
        let secret = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";
        let now = 1_785_000_000_i64;

        let current = totp_at(secret, now).unwrap();
        assert_eq!(totp_verify(secret, &current, now, 30, 30, None), Some(now));

        let previous = totp_at(secret, now - 30).unwrap();
        assert_eq!(
            totp_verify(secret, &previous, now, 30, 30, None),
            Some(now - 30),
            "the previous step is inside a 30-second behind-drift"
        );

        let next = totp_at(secret, now + 30).unwrap();
        assert_eq!(
            totp_verify(secret, &next, now, 30, 30, None),
            Some(now + 30)
        );

        let far = totp_at(secret, now + 90).unwrap();
        assert_eq!(totp_verify(secret, &far, now, 30, 30, None), None);

        assert_eq!(totp_verify(secret, "000000", now, 0, 0, None), None);
    }

    #[test]
    fn a_consumed_timestep_cannot_be_replayed() {
        let secret = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";
        let now = 1_785_000_000_i64;

        let current = totp_at(secret, now).unwrap();
        let consumed = totp_verify(secret, &current, now, 30, 30, None).unwrap();
        assert_eq!(consumed, now);

        assert_eq!(
            totp_verify(secret, &current, now, 30, 30, Some(consumed)),
            None,
            "the filter is STRICTLY greater than the consumed timestep"
        );

        let next = totp_at(secret, now + 30).unwrap();
        assert_eq!(
            totp_verify(secret, &next, now, 30, 30, Some(consumed)),
            Some(now + 30)
        );
    }

    #[test]
    fn a_random_secret_has_the_requested_length_and_alphabet() {
        let secret = base32_random(32);
        assert_eq!(secret.len(), 32);
        assert!(base32_decode(&secret).is_some());
    }
}
