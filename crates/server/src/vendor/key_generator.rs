use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, PoisonError};

use openssl::hash::MessageDigest;

type CacheKey = (Vec<u8>, Vec<u8>, usize, i32, usize);

pub fn generate_key(
    secret: &[u8],
    salt: &[u8],
    iterations: usize,
    digest: MessageDigest,
    length: usize,
) -> Vec<u8> {
    static CACHE: LazyLock<Mutex<HashMap<CacheKey, Vec<u8>>>> = LazyLock::new(Default::default);
    let cache_key = (
        secret.to_vec(),
        salt.to_vec(),
        iterations,
        digest.type_().as_raw(),
        length,
    );
    if let Some(key) = CACHE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&cache_key)
    {
        return key.clone();
    }
    let mut key = vec![0_u8; length];
    openssl::pkcs5::pbkdf2_hmac(secret, salt, iterations, digest, &mut key)
        .expect("PBKDF2 is available");
    CACHE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(cache_key, key.clone());
    key
}
