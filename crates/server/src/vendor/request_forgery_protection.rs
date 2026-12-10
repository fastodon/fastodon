use openssl::hash::MessageDigest;
use openssl::pkey::PKey;
use openssl::sign::Signer;

use crate::vendor::base64;
use crate::vendor::secure_random;

pub const AUTHENTICITY_TOKEN_LENGTH: usize = 32;
pub const GLOBAL_CSRF_TOKEN_IDENTIFIER: &str = "!real_csrf_token";
pub const SESSION_KEY: &str = "_csrf_token";
pub const PARAMETER_NAME: &str = "authenticity_token";

pub fn generate_csrf_token() -> String {
    secure_random::urlsafe_base64(AUTHENTICITY_TOKEN_LENGTH)
}

pub fn decode_csrf_token(encoded: &str) -> Option<Vec<u8>> {
    base64::urlsafe_decode64(encoded).ok()
}

pub fn encode_csrf_token(token: &[u8]) -> String {
    base64::urlsafe_encode64(token, false)
}

pub fn csrf_token_hmac(real_token: &[u8], identifier: &str) -> Vec<u8> {
    let key = PKey::hmac(real_token).expect("an HMAC key");
    let mut signer = Signer::new(MessageDigest::sha256(), &key).expect("SHA-256 is available");
    signer.update(identifier.as_bytes()).expect("HMAC update");
    signer.sign_to_vec().expect("HMAC finalize")
}

pub fn global_csrf_token(real_token: &[u8]) -> Vec<u8> {
    csrf_token_hmac(real_token, GLOBAL_CSRF_TOKEN_IDENTIFIER)
}

pub fn per_form_csrf_token(real_token: &[u8], action_path: &str, method: &str) -> Vec<u8> {
    csrf_token_hmac(
        real_token,
        &format!("{action_path}#{}", method.to_lowercase()),
    )
}

fn xor(pad: &[u8], value: &[u8]) -> Vec<u8> {
    value
        .iter()
        .enumerate()
        .map(|(index, byte)| byte ^ pad.get(index).copied().unwrap_or(0))
        .collect()
}

pub fn mask_token(raw_token: &[u8]) -> String {
    let mut pad = vec![0_u8; AUTHENTICITY_TOKEN_LENGTH];
    openssl::rand::rand_bytes(&mut pad).expect("a one-time pad");
    mask_token_with(raw_token, &pad)
}

pub fn mask_token_with(raw_token: &[u8], pad: &[u8]) -> String {
    let mut masked = pad.to_vec();
    masked.extend(xor(pad, raw_token));
    encode_csrf_token(&masked)
}

pub fn unmask_token(masked: &[u8]) -> Vec<u8> {
    let (pad, encrypted) = masked.split_at(AUTHENTICITY_TOKEN_LENGTH);
    xor(pad, encrypted)
}

pub fn form_authenticity_token(real_token: &[u8]) -> String {
    mask_token(&global_csrf_token(real_token))
}

fn chomp_slash(value: &str) -> &str {
    value.strip_suffix('/').unwrap_or(value)
}

pub fn valid_authenticity_token(
    real_token: &[u8],
    encoded_masked_token: &str,
    request_path: &str,
    request_method: &str,
) -> bool {
    if encoded_masked_token.is_empty() {
        return false;
    }
    let Some(masked) = decode_csrf_token(encoded_masked_token) else {
        return false;
    };
    if masked.len() == AUTHENTICITY_TOKEN_LENGTH {
        return secure_compare(&masked, real_token);
    }
    if masked.len() != AUTHENTICITY_TOKEN_LENGTH * 2 {
        return false;
    }
    let token = unmask_token(&masked);
    secure_compare(&token, &global_csrf_token(real_token))
        || secure_compare(&token, real_token)
        || secure_compare(
            &token,
            &per_form_csrf_token(real_token, chomp_slash(request_path), request_method),
        )
}

fn secure_compare(left: &[u8], right: &[u8]) -> bool {
    left.len() == right.len() && openssl::memcmp::eq(left, right)
}
