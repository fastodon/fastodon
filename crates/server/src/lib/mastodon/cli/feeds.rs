use crate::vendor::ruby_string::is_blank;
use std::collections::HashSet;

use chrono::{DateTime, Utc};
use futures_util::{stream, StreamExt};
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::services::precompute_feed_service;
use crate::error::AppError;
use crate::models::account;
use crate::models::user;

const BATCH_SIZE: i64 = 1_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildOptions {
    pub all: bool,
    pub concurrency: i64,
    pub verbose: bool,
    pub dry_run: bool,
    pub skip_filled_timelines: Option<String>,
}

impl Default for BuildOptions {
    fn default() -> Self {
        Self {
            all: false,
            concurrency: 5,
            verbose: false,
            dry_run: false,
            skip_filled_timelines: None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Summary {
    pub processed: usize,
    pub errors: Vec<(i64, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuildOutcome {
    All(Summary),
    Single,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Cannot run with this concurrency setting, must be at least 1")]
    InvalidConcurrency,
    #[error("No such account")]
    NoSuchAccount,
    #[error("No account(s) given")]
    NoAccounts,
    #[error("Redis is required when not running a dry run")]
    MissingRedis,
    #[error("Invalid active-user duration")]
    InvalidActiveDuration,
    #[error(transparent)]
    Application(#[from] AppError),
    #[error(transparent)]
    Redis(#[from] redis::RedisError),
    #[error(transparent)]
    Database(#[from] sqlx::Error),
}

fn active_cutoff(now: DateTime<Utc>) -> Result<DateTime<Utc>, Error> {
    let duration = chrono::Duration::try_days(user::active_duration_days())
        .ok_or(Error::InvalidActiveDuration)?;
    now.checked_sub_signed(duration)
        .ok_or(Error::InvalidActiveDuration)
}

async fn active_account_ids(
    pool: &PgPool,
    cutoff: DateTime<Utc>,
    after_id: i64,
) -> Result<Vec<i64>, AppError> {
    Ok(sqlx::query_scalar(
        "SELECT accounts.id FROM accounts INNER JOIN users ON users.account_id=accounts.id \
         WHERE users.confirmed_at IS NOT NULL AND users.current_sign_in_at >= $1 \
           AND accounts.suspended_at IS NULL AND accounts.id > $2 \
         ORDER BY accounts.id LIMIT $3",
    )
    .bind(cutoff.naive_utc())
    .bind(after_id)
    .bind(BATCH_SIZE)
    .fetch_all(pool)
    .await?)
}

pub async fn build(
    pool: &PgPool,
    mut redis: Option<&mut ConnectionManager>,
    username: Option<&str>,
    options: &BuildOptions,
    now: DateTime<Utc>,
) -> Result<BuildOutcome, Error> {
    if options.all || username.is_none() {
        if options.concurrency < 1 {
            return Err(Error::InvalidConcurrency);
        }
        let concurrency =
            usize::try_from(options.concurrency).map_err(|_| Error::InvalidConcurrency)?;
        let cutoff = active_cutoff(now)?;
        let redis_template = if options.dry_run {
            None
        } else {
            Some(redis.as_deref_mut().ok_or(Error::MissingRedis)?.clone())
        };
        let mut summary = Summary::default();
        let mut after_id = 0;
        loop {
            let ids = active_account_ids(pool, cutoff, after_id).await?;
            if ids.is_empty() {
                break;
            }
            after_id = ids[ids.len() - 1];
            let batch_len = ids.len();
            summary.processed += batch_len;
            let results = stream::iter(ids.into_iter().map(|id| {
                let pool = pool.clone();
                let mut redis = redis_template.clone();
                async move {
                    if options.verbose {
                        eprintln!("Processing {id}");
                    }
                    let result = if options.dry_run {
                        Ok(())
                    } else {
                        precompute_feed_service::call(
                            &pool,
                            redis.as_mut().expect("validated Redis"),
                            id,
                            options.skip_filled_timelines.is_some(),
                        )
                        .await
                    };
                    (id, result)
                }
            }))
            .buffer_unordered(concurrency)
            .collect::<Vec<_>>()
            .await;
            for (id, result) in results {
                if let Err(error) = result {
                    let error = error.to_string();
                    eprintln!("Error processing {id}: {error}");
                    summary.errors.push((id, error));
                }
            }
            if batch_len < BATCH_SIZE as usize {
                break;
            }
        }
        return Ok(BuildOutcome::All(summary));
    }

    let username = username.unwrap_or_default();
    if is_blank(username) {
        return Err(Error::NoAccounts);
    }
    let Some(account) = account::find_local(pool, username).await? else {
        return Err(Error::NoSuchAccount);
    };
    if !options.dry_run {
        precompute_feed_service::call(
            pool,
            redis.ok_or(Error::MissingRedis)?,
            account.id,
            options.skip_filled_timelines.is_some(),
        )
        .await?;
    }
    Ok(BuildOutcome::Single)
}

async fn scan_keys(
    redis: &mut ConnectionManager,
    pattern: &str,
) -> Result<Vec<String>, redis::RedisError> {
    let mut cursor = 0u64;
    let mut keys = Vec::new();
    loop {
        let (next, batch): (u64, Vec<String>) = redis::cmd("SCAN")
            .arg(cursor)
            .arg("MATCH")
            .arg(pattern)
            .arg("COUNT")
            .arg(BATCH_SIZE)
            .query_async(redis)
            .await?;
        keys.extend(batch);
        cursor = next;
        if cursor == 0 {
            break;
        }
    }
    Ok(keys)
}

async fn unlink(redis: &mut ConnectionManager, keys: &[String]) -> Result<(), redis::RedisError> {
    for batch in keys.chunks(BATCH_SIZE as usize) {
        if !batch.is_empty() {
            redis::cmd("UNLINK")
                .arg(batch)
                .query_async::<()>(redis)
                .await?;
        }
    }
    Ok(())
}

pub async fn clear(redis: &mut ConnectionManager) -> Result<(), Error> {
    clear_matching(redis, "feed:*").await
}

pub async fn clear_matching(redis: &mut ConnectionManager, pattern: &str) -> Result<(), Error> {
    let keys = scan_keys(redis, pattern).await?;
    unlink(redis, &keys).await?;
    Ok(())
}

fn key_id(key: &str) -> Option<i64> {
    key.split(':').nth(2).map(crate::vendor::ruby_coerce::to_i)
}

pub async fn vacuum_home(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    now: DateTime<Utc>,
) -> Result<(), Error> {
    let home_keys = scan_keys(redis, "feed:home:*").await?;
    prune_home_keys(pool, redis, now, &home_keys).await
}

pub async fn prune_home_keys(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    now: DateTime<Utc>,
    home_keys: &[String],
) -> Result<(), Error> {
    let cutoff = active_cutoff(now)?;
    for keys in home_keys.chunks(BATCH_SIZE as usize) {
        let ids = keys
            .iter()
            .filter_map(|key| key_id(key))
            .collect::<Vec<_>>();
        let known = sqlx::query_scalar::<_, i64>(
            "SELECT account_id FROM users WHERE confirmed_at IS NOT NULL \
             AND current_sign_in_at >= $1 AND account_id=ANY($2)",
        )
        .bind(cutoff.naive_utc())
        .bind(&ids)
        .fetch_all(pool)
        .await?
        .into_iter()
        .collect::<HashSet<_>>();
        let stale = keys
            .iter()
            .filter(|key| key_id(key).is_none_or(|id| !known.contains(&id)))
            .cloned()
            .collect::<Vec<_>>();
        unlink(redis, &stale).await?;
    }
    Ok(())
}

pub async fn vacuum_lists(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    now: DateTime<Utc>,
) -> Result<(), Error> {
    let list_keys = scan_keys(redis, "feed:list:*").await?;
    prune_list_keys(pool, redis, now, &list_keys).await
}

pub async fn prune_list_keys(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    now: DateTime<Utc>,
    list_keys: &[String],
) -> Result<(), Error> {
    let cutoff = active_cutoff(now)?;
    for keys in list_keys.chunks(BATCH_SIZE as usize) {
        let ids = keys
            .iter()
            .filter_map(|key| key_id(key))
            .collect::<Vec<_>>();
        let known = sqlx::query_scalar::<_, i64>(
            "SELECT lists.id FROM lists INNER JOIN users ON users.account_id=lists.account_id \
             WHERE users.confirmed_at IS NOT NULL AND users.current_sign_in_at >= $1 \
               AND lists.id=ANY($2)",
        )
        .bind(cutoff.naive_utc())
        .bind(&ids)
        .fetch_all(pool)
        .await?
        .into_iter()
        .collect::<HashSet<_>>();
        let stale = keys
            .iter()
            .filter(|key| key_id(key).is_none_or(|id| !known.contains(&id)))
            .cloned()
            .collect::<Vec<_>>();
        unlink(redis, &stale).await?;
    }
    Ok(())
}

pub fn build_message(outcome: &BuildOutcome, dry_run: bool) -> String {
    let suffix = if dry_run { " (DRY RUN)" } else { "" };
    match outcome {
        BuildOutcome::All(summary) => {
            format!(
                "Regenerated feeds for {} accounts {suffix}",
                summary.processed
            )
        }
        BuildOutcome::Single => format!("OK {suffix}"),
    }
}

pub const VACUUM_HOME_MESSAGE: &str = "Deleting orphaned home feeds…";
pub const VACUUM_LIST_MESSAGE: &str = "Deleting orphaned list feeds…";
