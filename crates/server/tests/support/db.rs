use std::time::Duration;

use redis::aio::ConnectionManager;
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;

pub fn database_url() -> String {
    std::env::var("TEST_DATABASE_URL")
        .unwrap_or_else(|_| "postgresql://localhost/mastodon_test".to_owned())
}

/// `url` with its database name replaced by `db`.
pub fn with_db(url: &str, db: &str) -> String {
    match url.rsplit_once('/') {
        Some((prefix, _)) => format!("{prefix}/{db}"),
        None => format!("{url}/{db}"),
    }
}

pub async fn pg() -> Option<PgPool> {
    let url = database_url();
    match PgPoolOptions::new()
        .acquire_timeout(Duration::from_secs(2))
        .connect(&url)
        .await
    {
        Ok(pool) => Some(pool),
        Err(_) => {
            eprintln!("skipping: PostgreSQL unavailable");
            None
        }
    }
}

pub fn redis_client(variable: &str, default_url: &str) -> Option<redis::Client> {
    redis::Client::open(std::env::var(variable).unwrap_or_else(|_| default_url.to_owned())).ok()
}

pub async fn redis_from(variable: &str, default_url: &str) -> Option<ConnectionManager> {
    match ConnectionManager::new(redis_client(variable, default_url)?).await {
        Ok(redis) => Some(redis),
        Err(_) => {
            eprintln!("skipping: Redis unavailable");
            None
        }
    }
}

pub async fn redis(default_url: &str) -> Option<ConnectionManager> {
    redis_from("TEST_REDIS_URL", default_url).await
}

pub async fn pg_and_redis(default_url: &str) -> Option<(PgPool, ConnectionManager)> {
    Some((pg().await?, redis(default_url).await?))
}
