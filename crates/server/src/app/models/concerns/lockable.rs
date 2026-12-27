use std::time::Duration;

use redis::aio::ConnectionManager;

use crate::vendor::redis_lock::{self, Options};

pub const DEFAULT_AUTORELEASE: Duration = Duration::from_secs(15 * 60);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("Could not acquire lock for {0}, try again later")]
pub struct RaceConditionError(pub String);

pub fn lock_key(lock_name: &str) -> String {
    format!("lock:{lock_name}")
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Redis(#[from] redis::RedisError),
    #[error(transparent)]
    RaceCondition(#[from] RaceConditionError),
}

impl From<Error> for crate::error::AppError {
    fn from(error: Error) -> Self {
        match error {
            Error::Redis(error) => Self::Redis(error),
            Error::RaceCondition(error) => Self::Internal(error.to_string()),
        }
    }
}

pub async fn with_redis_lock<T, F, Fut>(
    redis: &mut ConnectionManager,
    lock_name: &str,
    autorelease: Duration,
    raise_on_failure: bool,
    token: impl Into<String>,
    body: F,
) -> Result<Option<T>, Error>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = T>,
{
    let options = Options::new(lock_key(lock_name)).autorelease(autorelease);
    let (acquired, value) = redis_lock::acquire(redis, options, token, body).await?;

    if acquired {
        return Ok(value);
    }
    if raise_on_failure {
        return Err(RaceConditionError(lock_name.to_owned()).into());
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_carries_the_lock_prefix() {
        assert_eq!(
            lock_key("fetch:https://example.com/a"),
            "lock:fetch:https://example.com/a"
        );
    }

    #[test]
    fn the_race_condition_message_is_upstreams() {
        assert_eq!(
            RaceConditionError("create:https://x/1".into()).to_string(),
            "Could not acquire lock for create:https://x/1, try again later"
        );
    }

    #[test]
    fn the_default_autorelease_is_the_concerns_not_the_gems() {
        assert_eq!(DEFAULT_AUTORELEASE, Duration::from_secs(900));
        assert_ne!(DEFAULT_AUTORELEASE, redis_lock::DEFAULT_AUTORELEASE);
    }

    async fn connect() -> Option<ConnectionManager> {
        let url =
            std::env::var("TEST_REDIS_URL").unwrap_or_else(|_| "redis://localhost:6379".to_owned());
        redis::Client::open(url)
            .ok()?
            .get_connection_manager_with_config(crate::config::redis::manager_config())
            .await
            .ok()
    }

    #[tokio::test]
    async fn a_contended_lock_raises_or_returns_by_the_flag() {
        let Some(mut redis) = connect().await else {
            return;
        };
        let name = "test:lockable:contended";
        let _: () = redis::cmd("DEL")
            .arg(lock_key(name))
            .query_async(&mut redis)
            .await
            .unwrap();

        let mut holder = redis_lock::RedisLock::new(
            Options::new(lock_key(name)).autorelease(DEFAULT_AUTORELEASE),
            "held",
        );
        assert!(holder.acquire(&mut redis).await.unwrap());

        let raised = with_redis_lock(&mut redis, name, DEFAULT_AUTORELEASE, true, "a", || async {
            1
        })
        .await;
        assert!(matches!(raised, Err(Error::RaceCondition(_))));

        let quiet = with_redis_lock(
            &mut redis,
            name,
            DEFAULT_AUTORELEASE,
            false,
            "b",
            || async { 1 },
        )
        .await
        .unwrap();
        assert_eq!(quiet, None, "raise_on_failure: false yields nil");

        holder.release(&mut redis).await.unwrap();

        let value = with_redis_lock(&mut redis, name, DEFAULT_AUTORELEASE, true, "c", || async {
            99
        })
        .await
        .unwrap();
        assert_eq!(value, Some(99));
    }
}
