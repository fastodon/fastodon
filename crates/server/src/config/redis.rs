use redis::aio::ConnectionManager;

use crate::support::redis_configuration::{Config, Env as RedisEnv};

pub fn base_url(env: &RedisEnv) -> String {
    Config::base(env).url
}

pub fn manager_config() -> redis::aio::ConnectionManagerConfig {
    redis::aio::ConnectionManagerConfig::new()
        .set_connection_timeout(None)
        .set_response_timeout(None)
}

pub async fn connect_with(config: &Config) -> redis::RedisResult<ConnectionManager> {
    let client = redis::Client::open(config.url.as_str())?;
    ConnectionManager::new_with_config(client, manager_config()).await
}

pub async fn connect() -> redis::RedisResult<ConnectionManager> {
    let env = crate::config::env::process();
    let is_test = crate::config::RailsEnv::from_env(env).is_test();
    connect_with(&Config::base_in(env, is_test)).await
}

pub async fn connect_sidekiq() -> redis::RedisResult<ConnectionManager> {
    let env = crate::config::env::process();
    let is_test = crate::config::RailsEnv::from_env(env).is_test();
    connect_with(&Config::sidekiq_in(env, is_test)).await
}

pub async fn sidekiq_connection(
    fallback: &ConnectionManager,
) -> redis::RedisResult<ConnectionManager> {
    static SIDEKIQ: std::sync::LazyLock<Option<Config>> = std::sync::LazyLock::new(|| {
        let env = crate::config::env::process();
        let is_test = crate::config::RailsEnv::from_env(env).is_test();
        let sidekiq = Config::sidekiq_in(env, is_test);
        (Config::base_in(env, is_test) != sidekiq).then_some(sidekiq)
    });
    // Its own Redis: connected once, then shared, as Sidekiq's pool is.
    static CONNECTION: tokio::sync::OnceCell<ConnectionManager> =
        tokio::sync::OnceCell::const_new();
    match &*SIDEKIQ {
        Some(sidekiq) => CONNECTION
            .get_or_try_init(|| connect_with(sidekiq))
            .await
            .cloned(),
        None => Ok(fallback.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::config::env::from_pairs as env;

    #[test]
    fn the_connection_url_comes_from_the_ported_configuration() {
        assert_eq!(base_url(&env(&[])), "redis://localhost:6379/0");
        assert_eq!(
            base_url(&env(&[("REDIS_HOST", "redis.internal"), ("REDIS_DB", "3")])),
            "redis://redis.internal:6379/3"
        );
        assert_eq!(
            base_url(&env(&[("REDIS_URL", "redis://elsewhere:6380/1")])),
            "redis://elsewhere:6380/1"
        );
        assert_eq!(
            base_url(&env(&[
                ("REDIS_HOST", "redis.internal"),
                ("REDIS_PASSWORD", "s3cr3t"),
            ])),
            "redis://:s3cr3t@redis.internal:6379/0"
        );
        assert_eq!(
            base_url(&env(&[
                ("REDIS_HOST", "redis.internal"),
                ("REDIS_USER", "bob"),
                ("REDIS_PASSWORD", "s3cr3t"),
                ("REDIS_PORT", "6380"),
            ])),
            "redis://bob:s3cr3t@redis.internal:6380/0"
        );
    }
}
