//! `ActiveSupport::Cache::RedisCacheStore` over Mastodon's keys. An entry is in its format
//! (`ActiveSupport::Cache::Coder`), the value a Marshal object of a class Mastodon does not
//! have: Rails reads it as a miss and writes its own, as Fastodon does with Rails' entries.
//! Raw entries are plain strings on both sides.

use redis::aio::ConnectionManager;
use redis::AsyncCommands;
use serde_json::Value;

use crate::error::AppResult;
use crate::support::redis_configuration::{CACHE_EXPIRES_IN, CACHE_NAMESPACE};
use crate::vendor::ruby_marshal;

/// `Coder::SIGNATURE`, then `OBJECT_DUMP_TYPE`.
const ENTRY_SIGNATURE: &[u8] = b"\x00\x11\x01";
const ENTRY_CLASS: &str = "Fastodon::Cache::Entry";

fn encode(value: &Value, expires_in: Option<i64>, now: f64) -> Vec<u8> {
    let expires_at = expires_in.map_or(-1.0, |seconds| now + seconds as f64);
    let mut entry = ENTRY_SIGNATURE.to_vec();
    entry.extend(expires_at.to_le_bytes());
    // No version.
    entry.extend((-1_i32).to_le_bytes());
    entry.extend(ruby_marshal::dump_user_defined(
        ENTRY_CLASS,
        value.to_string().as_bytes(),
    ));
    entry
}

fn decode(entry: &[u8], now: f64) -> Option<Value> {
    let rest = entry.strip_prefix(ENTRY_SIGNATURE)?;
    let expires_at = f64::from_le_bytes(rest.get(..8)?.try_into().ok()?);
    let version_length = i32::from_le_bytes(rest.get(8..12)?.try_into().ok()?);
    if version_length != -1 || (0.0..=now).contains(&expires_at) {
        return None;
    }
    serde_json::from_slice(ruby_marshal::load_user_defined(&rest[12..], ENTRY_CLASS)?).ok()
}

fn now() -> f64 {
    chrono::Utc::now().timestamp_micros() as f64 / 1_000_000.0
}

pub fn normalize_key(key: &str) -> String {
    format!("{CACHE_NAMESPACE}:{key}")
}

pub async fn read(redis: &mut ConnectionManager, key: &str) -> AppResult<Option<Value>> {
    match redis.get::<_, Option<Vec<u8>>>(normalize_key(key)).await {
        Ok(entry) => Ok(entry.and_then(|entry| decode(&entry, now()))),
        Err(error) => {
            cache_error("read_entry", "nil", &error);
            Ok(None)
        }
    }
}

pub async fn read_multi(
    redis: &mut ConnectionManager,
    keys: &[String],
) -> AppResult<Vec<Option<Value>>> {
    if keys.is_empty() {
        return Ok(Vec::new());
    }
    let namespaced: Vec<String> = keys.iter().map(|key| normalize_key(key)).collect();
    match redis::cmd("MGET")
        .arg(&namespaced)
        .query_async::<Vec<Option<Vec<u8>>>>(redis)
        .await
    {
        Ok(entries) => {
            let now = now();
            Ok(entries
                .into_iter()
                .map(|entry| entry.and_then(|entry| decode(&entry, now)))
                .collect())
        }
        Err(error) => {
            cache_error("read_multi_entries", "{}", &error);
            Ok(vec![None; keys.len()])
        }
    }
}

pub async fn write(redis: &mut ConnectionManager, key: &str, value: &Value) -> AppResult<()> {
    write_with_expiry(redis, key, value, Some(CACHE_EXPIRES_IN)).await
}

pub async fn write_with_expiry(
    redis: &mut ConnectionManager,
    key: &str,
    value: &Value,
    expires_in: Option<i64>,
) -> AppResult<()> {
    let expires_in = expires_in.filter(|seconds| *seconds > 0);
    let encoded = encode(value, expires_in, now());
    let key = normalize_key(key);
    let result: redis::RedisResult<()> = match expires_in {
        Some(seconds) => redis.set_ex(key, encoded, seconds as u64).await,
        None => redis.set(key, encoded).await,
    };
    if let Err(error) = result {
        cache_error("write_entry", "nil", &error);
    }
    Ok(())
}

pub async fn read_raw(redis: &mut ConnectionManager, key: &str) -> AppResult<Option<String>> {
    match redis.get::<_, Option<Vec<u8>>>(normalize_key(key)).await {
        Ok(value) => Ok(value.and_then(|value| String::from_utf8(value).ok())),
        Err(error) => {
            cache_error("read_entry", "nil", &error);
            Ok(None)
        }
    }
}

pub async fn write_raw_with_expiry(
    redis: &mut ConnectionManager,
    key: &str,
    body: &str,
    expires_in_seconds: i64,
) -> AppResult<()> {
    let key = normalize_key(key);
    let result: redis::RedisResult<()> = if expires_in_seconds > 0 {
        redis.set_ex(key, body, expires_in_seconds as u64).await
    } else {
        redis.set(key, body).await
    };
    if let Err(error) = result {
        cache_error("write_entry", "nil", &error);
    }
    Ok(())
}

pub async fn delete(redis: &mut ConnectionManager, key: &str) -> AppResult<()> {
    if let Err(error) = redis.del::<_, i64>(normalize_key(key)).await {
        cache_error("delete_entry", "false", &error);
    }
    Ok(())
}

/// `delete_multi`: one DEL for all the keys.
pub async fn delete_multi(
    redis: &mut ConnectionManager,
    keys: impl IntoIterator<Item = impl AsRef<str>>,
) -> AppResult<()> {
    let keys: Vec<String> = keys
        .into_iter()
        .map(|key| normalize_key(key.as_ref()))
        .collect();
    if keys.is_empty() {
        return Ok(());
    }
    if let Err(error) = redis.del::<_, i64>(keys).await {
        cache_error("delete_multi_entries", "false", &error);
    }
    Ok(())
}

fn cache_error(method: &str, returning: &str, error: &redis::RedisError) {
    tracing::error!("RedisCacheStore: {method} failed, returned {returning}: RedisError: {error}");
}

pub async fn fetch_with_expiry<F, Fut>(
    redis: &mut ConnectionManager,
    key: &str,
    expires_in_seconds: i64,
    compute: F,
) -> AppResult<Value>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = AppResult<Value>>,
{
    if let Some(hit) = read(redis, key).await? {
        return Ok(hit);
    }
    let value = compute().await?;
    write_with_expiry(redis, key, &value, Some(expires_in_seconds)).await?;
    Ok(value)
}

pub async fn delete_matched(redis: &mut ConnectionManager, pattern: &str) -> AppResult<u64> {
    let namespaced = normalize_key(pattern);
    let mut cursor: u64 = 0;
    let mut deleted = 0_u64;
    loop {
        let (next, keys): (u64, Vec<String>) = redis::cmd("SCAN")
            .arg(cursor)
            .arg("MATCH")
            .arg(&namespaced)
            .arg("COUNT")
            .arg(1000)
            .query_async(redis)
            .await?;
        if !keys.is_empty() {
            let removed: i64 = redis::cmd("DEL").arg(&keys).query_async(redis).await?;
            deleted += removed.max(0) as u64;
        }
        if next == 0 {
            break;
        }
        cursor = next;
    }
    Ok(deleted)
}

pub async fn fetch<F, Fut>(redis: &mut ConnectionManager, key: &str, compute: F) -> AppResult<Value>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = AppResult<Value>>,
{
    if let Some(hit) = read(redis, key).await? {
        return Ok(hit);
    }
    let value = compute().await?;
    write(redis, key, &value).await?;
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_is_read_back_until_it_expires() {
        let value = serde_json::json!({"t": "str", "v": "Mastodon"});
        let entry = encode(&value, Some(600), 1_000.5);
        assert_eq!(decode(&entry, 1_000.5), Some(value.clone()));
        assert_eq!(decode(&entry, 1_600.5), None);
        assert_eq!(decode(&encode(&value, None, 1_000.5), 1e12), Some(value));
        // Rails' header: signature, object type, `expires_at`, no version.
        assert_eq!(&entry[..3], b"\x00\x11\x01");
        assert_eq!(&entry[3..11], 1_600.5_f64.to_le_bytes());
        assert_eq!(&entry[11..15], b"\xff\xff\xff\xff");
        assert_eq!(&entry[15..19], b"\x04\x08u:");
    }

    #[test]
    fn an_entry_rails_wrote_is_a_miss() {
        // `Setting.noindex` (false) and a String, as Mastodon 5.0 cached them.
        let marshalled = b"\x00\x11\x01Xk2aW\xc7\xdaA\xff\xff\xff\xff\x04\x08F";
        let string = b"\x00\x11\x02\x00\x00\x00\x00\x00\x00\xf0\xbf\xff\xff\xff\xffMastodon";
        assert_eq!(decode(marshalled, 0.0), None);
        assert_eq!(decode(string, 0.0), None);
        assert_eq!(decode(b"{\"t\":\"str\"}", 0.0), None);
    }

    #[test]
    fn the_namespace_is_the_configured_one() {
        assert_eq!(normalize_key("fan-out/1"), "cache:fan-out/1");
        assert_eq!(CACHE_NAMESPACE, "cache");
        assert_eq!(CACHE_EXPIRES_IN, 600);
    }
}
