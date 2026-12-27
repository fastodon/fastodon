use std::time::Duration;

use redis::aio::ConnectionManager;
use redis::AsyncCommands;

pub const DEFAULT_AUTORELEASE: Duration = Duration::from_secs(10);
pub const DEFAULT_RETRY_TIMEOUT: Duration = Duration::from_secs(10);
pub const DEFAULT_RETRY_SLEEP: Duration = Duration::from_millis(100);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Release {
    Success,
    AlreadyReleased,
    NotAcquired,
}

#[derive(Debug, Clone)]
pub struct Options {
    pub key: String,
    pub autorelease: Duration,
    pub retry: bool,
    pub retry_timeout: Duration,
    pub retry_sleep: Duration,
}

impl Options {
    pub fn new(key: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            autorelease: DEFAULT_AUTORELEASE,
            retry: true,
            retry_timeout: DEFAULT_RETRY_TIMEOUT,
            retry_sleep: DEFAULT_RETRY_SLEEP,
        }
    }

    pub fn autorelease(mut self, autorelease: Duration) -> Self {
        self.autorelease = autorelease;
        self
    }
}

const RELEASE_SCRIPT: &str = r#"if redis.call("get",KEYS[1]) == ARGV[1] then return redis.call("del",KEYS[1]) else return nil end"#;

#[derive(Debug)]
pub struct RedisLock {
    options: Options,
    token: String,
    acquired_token: Option<String>,
    pub last_acquire_retries: u32,
}

impl RedisLock {
    pub fn new(options: Options, token: impl Into<String>) -> Self {
        Self {
            options,
            token: token.into(),
            acquired_token: None,
            last_acquire_retries: 0,
        }
    }

    pub fn acquired(&self) -> bool {
        self.acquired_token.is_some()
    }

    pub async fn acquire(&mut self, redis: &mut ConnectionManager) -> redis::RedisResult<bool> {
        let first_try = std::time::Instant::now();
        let mut retries = 0u32;

        loop {
            let expire_ms = self.options.autorelease.as_millis() as u64;
            let acquired: Option<String> = redis
                .set_options(
                    &self.options.key,
                    &self.token,
                    redis::SetOptions::default()
                        .conditional_set(redis::ExistenceCheck::NX)
                        .with_expiration(redis::SetExpiry::PX(expire_ms)),
                )
                .await?;

            if acquired.is_some() {
                self.acquired_token = Some(self.token.clone());
                break;
            }

            self.acquired_token = None;

            if !self.options.retry || first_try.elapsed() >= self.options.retry_timeout {
                break;
            }

            tokio::time::sleep(self.options.retry_sleep).await;
            retries += 1;
        }

        self.last_acquire_retries = retries;
        Ok(self.acquired())
    }

    pub async fn release(&mut self, redis: &mut ConnectionManager) -> redis::RedisResult<Release> {
        let Some(token) = self.acquired_token.take() else {
            return Ok(Release::NotAcquired);
        };

        let deleted: Option<i64> = crate::vendor::redis_script!(RELEASE_SCRIPT)
            .key(&self.options.key)
            .arg(token)
            .invoke_async(redis)
            .await?;

        Ok(match deleted {
            Some(_) => Release::Success,
            None => Release::AlreadyReleased,
        })
    }
}

pub async fn acquire<T, F, Fut>(
    redis: &mut ConnectionManager,
    options: Options,
    token: impl Into<String>,
    body: F,
) -> redis::RedisResult<(bool, Option<T>)>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = T>,
{
    let mut lock = RedisLock::new(options, token);
    let acquired = lock.acquire(redis).await?;

    if !acquired {
        return Ok((false, None));
    }

    let value = body().await;
    lock.release(redis).await?;
    Ok((true, Some(value)))
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn connect() -> Option<ConnectionManager> {
        let url =
            std::env::var("TEST_REDIS_URL").unwrap_or_else(|_| "redis://localhost:6379".to_owned());
        redis::Client::open(url)
            .ok()?
            .get_connection_manager_with_config(crate::config::redis::manager_config())
            .await
            .ok()
    }

    fn key(name: &str) -> String {
        format!("test:redis_lock:{name}")
    }

    #[tokio::test]
    async fn a_lock_is_exclusive_and_the_second_holder_does_not_steal_it() {
        let Some(mut redis) = connect().await else {
            return;
        };
        let name = key("exclusive");
        let _: () = redis::cmd("DEL")
            .arg(&name)
            .query_async(&mut redis)
            .await
            .unwrap();

        let mut first = RedisLock::new(Options::new(name.clone()), "token-one");
        assert!(first.acquire(&mut redis).await.unwrap());

        let mut second = RedisLock::new(
            Options {
                retry: false,
                ..Options::new(name.clone())
            },
            "token-two",
        );
        assert!(!second.acquire(&mut redis).await.unwrap());
        assert!(!second.acquired());

        assert_eq!(
            second.release(&mut redis).await.unwrap(),
            Release::NotAcquired
        );
        let still_held: Option<String> = redis::cmd("GET")
            .arg(&name)
            .query_async(&mut redis)
            .await
            .unwrap();
        assert_eq!(still_held.as_deref(), Some("token-one"));

        assert_eq!(first.release(&mut redis).await.unwrap(), Release::Success);
        let gone: Option<String> = redis::cmd("GET")
            .arg(&name)
            .query_async(&mut redis)
            .await
            .unwrap();
        assert_eq!(gone, None);
    }

    #[tokio::test]
    async fn releasing_a_stolen_key_reports_already_released_and_leaves_it() {
        let Some(mut redis) = connect().await else {
            return;
        };
        let name = key("stolen");
        let _: () = redis::cmd("DEL")
            .arg(&name)
            .query_async(&mut redis)
            .await
            .unwrap();

        let mut mine = RedisLock::new(Options::new(name.clone()), "token-mine");
        assert!(mine.acquire(&mut redis).await.unwrap());

        let _: () = redis::cmd("SET")
            .arg(&name)
            .arg("token-theirs")
            .query_async(&mut redis)
            .await
            .unwrap();

        assert_eq!(
            mine.release(&mut redis).await.unwrap(),
            Release::AlreadyReleased
        );
        let theirs: Option<String> = redis::cmd("GET")
            .arg(&name)
            .query_async(&mut redis)
            .await
            .unwrap();
        assert_eq!(
            theirs.as_deref(),
            Some("token-theirs"),
            "the other holder's key must survive"
        );

        let _: () = redis::cmd("DEL")
            .arg(&name)
            .query_async(&mut redis)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn autorelease_is_set_as_a_millisecond_expiry() {
        let Some(mut redis) = connect().await else {
            return;
        };
        let name = key("autorelease");
        let _: () = redis::cmd("DEL")
            .arg(&name)
            .query_async(&mut redis)
            .await
            .unwrap();

        let mut lock = RedisLock::new(
            Options::new(name.clone()).autorelease(Duration::from_secs(900)),
            "token",
        );
        assert!(lock.acquire(&mut redis).await.unwrap());

        let ttl: i64 = redis::cmd("PTTL")
            .arg(&name)
            .query_async(&mut redis)
            .await
            .unwrap();
        assert!(
            (899_000..=900_000).contains(&ttl),
            "pttl {ttl} is not the 15-minute autorelease Lockable asks for"
        );

        lock.release(&mut redis).await.unwrap();
    }

    #[tokio::test]
    async fn the_block_runs_only_when_acquired() {
        let Some(mut redis) = connect().await else {
            return;
        };
        let name = key("block");
        let _: () = redis::cmd("DEL")
            .arg(&name)
            .query_async(&mut redis)
            .await
            .unwrap();

        let (acquired, value) = acquire(
            &mut redis,
            Options::new(name.clone()),
            "token-a",
            || async { 42 },
        )
        .await
        .unwrap();
        assert!(acquired);
        assert_eq!(value, Some(42));

        let gone: Option<String> = redis::cmd("GET")
            .arg(&name)
            .query_async(&mut redis)
            .await
            .unwrap();
        assert_eq!(gone, None);

        let mut holder = RedisLock::new(Options::new(name.clone()), "held");
        assert!(holder.acquire(&mut redis).await.unwrap());

        let (acquired, value) = acquire(
            &mut redis,
            Options {
                retry: false,
                ..Options::new(name.clone())
            },
            "token-b",
            || async { 7 },
        )
        .await
        .unwrap();
        assert!(!acquired);
        assert_eq!(value, None);

        holder.release(&mut redis).await.unwrap();
    }
}
