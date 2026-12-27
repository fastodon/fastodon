use chrono::{DateTime, Utc};
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::config::Env;
use crate::error::AppResult;

const DEFAULT_RETENTION_SECONDS: i64 = 365 * 24 * 60 * 60;

const BATCH_SIZE: i64 = 1_000;

pub fn ip_retention_seconds(env: &Env) -> i64 {
    retention(env, "IP_RETENTION_PERIOD")
}

pub fn session_retention_seconds(env: &Env) -> i64 {
    retention(env, "SESSION_RETENTION_PERIOD")
}

fn retention(env: &Env, name: &str) -> i64 {
    match crate::config::env::get(env, name) {
        Some(value) => crate::vendor::ruby_coerce::to_i(value),
        None => DEFAULT_RETENTION_SECONDS,
    }
}

pub async fn perform(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    env: &Env,
    now: DateTime<Utc>,
) -> AppResult<()> {
    clean_ip_columns(pool, redis, env, now).await?;
    clean_expired_ip_blocks(pool, redis, now).await
}

async fn clean_ip_columns(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    env: &Env,
    now: DateTime<Utc>,
) -> AppResult<()> {
    let session_cutoff =
        (now - chrono::Duration::seconds(session_retention_seconds(env))).naive_utc();
    let ip_cutoff = (now - chrono::Duration::seconds(ip_retention_seconds(env))).naive_utc();

    crate::models::session_activation::destroy_updated_before(
        pool,
        redis,
        session_cutoff,
        BATCH_SIZE,
    )
    .await?;

    sqlx::query("UPDATE session_activations SET ip = NULL WHERE updated_at < $1")
        .bind(ip_cutoff)
        .execute(pool)
        .await?;

    sqlx::query("UPDATE users SET sign_up_ip = NULL WHERE current_sign_in_at < $1")
        .bind(ip_cutoff)
        .execute(pool)
        .await?;

    sqlx::query("DELETE FROM login_activities WHERE created_at < $1")
        .bind(ip_cutoff)
        .execute(pool)
        .await?;

    sqlx::query("UPDATE oauth_access_tokens SET last_used_ip = NULL WHERE last_used_at < $1")
        .bind(ip_cutoff)
        .execute(pool)
        .await?;

    Ok(())
}

/// `IpBlock.expired.in_batches.destroy_all`: each destroy resets the cache.
async fn clean_expired_ip_blocks(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    now: DateTime<Utc>,
) -> AppResult<()> {
    let removed =
        sqlx::query("DELETE FROM ip_blocks WHERE expires_at IS NOT NULL AND expires_at < $1")
            .bind(now.naive_utc())
            .execute(pool)
            .await?
            .rows_affected();
    if removed > 0 {
        crate::models::ip_block::reset_cache(redis).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_retention_periods_default_to_one_year() {
        let env = Env::new();
        assert_eq!(ip_retention_seconds(&env), 365 * 24 * 60 * 60);
        assert_eq!(session_retention_seconds(&env), 365 * 24 * 60 * 60);
    }

    #[test]
    fn the_environment_is_read_the_way_ruby_reads_it() {
        let mut env = Env::new();
        env.insert("IP_RETENTION_PERIOD".to_owned(), "86400".to_owned());
        env.insert(
            "SESSION_RETENTION_PERIOD".to_owned(),
            "not a number".to_owned(),
        );
        assert_eq!(ip_retention_seconds(&env), 86_400);
        assert_eq!(session_retention_seconds(&env), 0);
    }
}
