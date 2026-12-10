use redis::aio::ConnectionManager;
use redis::AsyncCommands;
use serde_json::Value;

use crate::error::AppResult;
use crate::support::redis_configuration::{CACHE_EXPIRES_IN, CACHE_NAMESPACE};

pub fn normalize_key(key: &str) -> String {
    format!("{CACHE_NAMESPACE}:{key}")
}

pub async fn read(redis: &mut ConnectionManager, key: &str) -> AppResult<Option<Value>> {
    match redis.get::<_, Option<String>>(normalize_key(key)).await {
        Ok(raw) => Ok(raw.and_then(|raw| serde_json::from_str(&raw).ok())),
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
        .query_async::<Vec<Option<String>>>(redis)
        .await
    {
        Ok(raw) => Ok(raw
            .into_iter()
            .map(|raw| raw.and_then(|raw| serde_json::from_str(&raw).ok()))
            .collect()),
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
    let encoded = value.to_string();
    let key = normalize_key(key);
    let result: redis::RedisResult<()> = match expires_in.filter(|seconds| *seconds > 0) {
        Some(seconds) => redis.set_ex(key, encoded, seconds as u64).await,
        None => redis.set(key, encoded).await,
    };
    if let Err(error) = result {
        cache_error("write_entry", "nil", &error);
    }
    Ok(())
}

pub async fn read_raw(redis: &mut ConnectionManager, key: &str) -> AppResult<Option<String>> {
    match redis.get(normalize_key(key)).await {
        Ok(value) => Ok(value),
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
    fn the_namespace_is_the_configured_one() {
        assert_eq!(normalize_key("fan-out/1"), "cache:fan-out/1");
        assert_eq!(CACHE_NAMESPACE, "cache");
        assert_eq!(CACHE_EXPIRES_IN, 600);
    }
}
