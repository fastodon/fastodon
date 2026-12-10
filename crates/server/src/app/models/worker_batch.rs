use crate::vendor::ruby_string::is_blank;
use std::collections::HashMap;
use std::future::Future;

use redis::aio::ConnectionManager;
use redis::AsyncCommands;

use crate::error::AppResult;
use crate::models::async_refresh::AsyncRefresh;

pub const TTL_SECONDS: i64 = 3_600;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkerBatch {
    id: String,
}

impl WorkerBatch {
    pub fn new(id: Option<&str>) -> Self {
        Self {
            id: id
                .map(str::to_owned)
                .unwrap_or_else(|| crate::vendor::secure_random::hex(12)),
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub async fn connect(
        &self,
        redis: &mut ConnectionManager,
        async_refresh_key: &str,
        threshold: f64,
    ) -> Result<(), redis::RedisError> {
        let fields = [
            ("async_refresh_key", async_refresh_key.to_owned()),
            ("threshold", threshold.to_string()),
        ];
        redis.hset_multiple(self.key(None), &fields).await
    }

    pub async fn within<'a, T, F, Fut>(&'a self, body: F) -> T
    where
        F: FnOnce(&'a Self) -> Fut,
        Fut: Future<Output = T>,
    {
        crate::support::mastodon::worker_batch_middleware::scope(self.id.clone(), body(self)).await
    }

    pub async fn add_jobs(
        &self,
        redis: &mut ConnectionManager,
        jids: &[String],
    ) -> Result<(), redis::RedisError> {
        if jids.is_empty() {
            return Ok(());
        }
        let jobs_key = self.key(Some("jobs"));
        let key = self.key(None);
        let mut pipeline = redis::pipe();
        pipeline
            .atomic()
            .cmd("SADD")
            .arg(&jobs_key)
            .arg(jids)
            .ignore()
            .cmd("EXPIRE")
            .arg(&jobs_key)
            .arg(TTL_SECONDS)
            .ignore()
            .cmd("HINCRBY")
            .arg(&key)
            .arg("pending")
            .arg(jids.len())
            .ignore()
            .cmd("EXPIRE")
            .arg(&key)
            .arg(TTL_SECONDS)
            .ignore();
        pipeline.query_async(redis).await
    }

    pub async fn remove_job(
        &self,
        redis: &mut ConnectionManager,
        jid: &str,
        increment: bool,
    ) -> AppResult<()> {
        let key = self.key(None);
        let (_, pending, processed, async_refresh_key, threshold): (
            i64,
            i64,
            i64,
            Option<String>,
            Option<String>,
        ) = redis::pipe()
            .atomic()
            .cmd("SREM")
            .arg(self.key(Some("jobs")))
            .arg(jid)
            .cmd("HINCRBY")
            .arg(&key)
            .arg("pending")
            .arg(-1)
            .cmd("HINCRBY")
            .arg(&key)
            .arg("processed")
            .arg(1)
            .cmd("HGET")
            .arg(&key)
            .arg("async_refresh_key")
            .cmd("HGET")
            .arg(&key)
            .arg("threshold")
            .query_async(redis)
            .await?;
        let mut async_refresh = match async_refresh_key.filter(|value| !is_blank(value)) {
            Some(key) => Some(AsyncRefresh::new(redis, &key).await?),
            None => None,
        };
        if increment {
            if let Some(refresh) = async_refresh.as_mut() {
                refresh.increment_result_count(redis, 1).await?;
            }
        }
        let threshold = threshold
            .as_deref()
            .map(crate::vendor::ruby_coerce::to_f)
            .unwrap_or(1.0);
        if pending == 0 || processed as f64 >= threshold * (processed + pending) as f64 {
            if let Some(refresh) = async_refresh.as_mut() {
                refresh.finish(redis).await?;
            }
            self.cleanup(redis).await?;
        }
        Ok(())
    }

    pub async fn finish(&self, redis: &mut ConnectionManager) -> AppResult<()> {
        let async_refresh_key: Option<String> =
            redis.hget(self.key(None), "async_refresh_key").await?;
        if let Some(key) = async_refresh_key.filter(|value| !is_blank(value)) {
            AsyncRefresh::new(redis, &key).await?.finish(redis).await?;
        }
        self.cleanup(redis).await?;
        Ok(())
    }

    pub async fn jobs(
        &self,
        redis: &mut ConnectionManager,
    ) -> Result<Vec<String>, redis::RedisError> {
        redis.smembers(self.key(Some("jobs"))).await
    }

    pub async fn info(
        &self,
        redis: &mut ConnectionManager,
    ) -> Result<HashMap<String, String>, redis::RedisError> {
        redis.hgetall(self.key(None)).await
    }

    fn key(&self, suffix: Option<&str>) -> String {
        match suffix {
            Some(suffix) => format!("worker_batch:{}:{suffix}", self.id),
            None => format!("worker_batch:{}", self.id),
        }
    }

    async fn cleanup(&self, redis: &mut ConnectionManager) -> Result<(), redis::RedisError> {
        let _: i64 = redis::cmd("DEL")
            .arg(self.key(None))
            .arg(self.key(Some("jobs")))
            .query_async(redis)
            .await?;
        Ok(())
    }
}
