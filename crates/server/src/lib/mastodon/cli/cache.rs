use futures_util::{stream, StreamExt};
use redis::aio::ConnectionManager;
use sqlx::PgPool;

const BATCH_SIZE: i64 = 1_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecountType {
    Accounts,
    Statuses,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Summary {
    pub processed: usize,
    pub errors: Vec<(i64, String)>,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Cannot run with this concurrency setting, must be at least 1")]
    InvalidConcurrency,
    #[error("Unknown type: {0}")]
    UnknownType(String),
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    #[error(transparent)]
    Redis(#[from] redis::RedisError),
}

pub fn recount_type(value: &str) -> Result<RecountType, Error> {
    match value {
        "accounts" => Ok(RecountType::Accounts),
        "statuses" => Ok(RecountType::Statuses),
        _ => Err(Error::UnknownType(value.to_owned())),
    }
}

pub async fn clear(redis: Option<&mut ConnectionManager>) -> Result<(), Error> {
    if let Some(redis) = redis {
        clear_namespace(redis, crate::support::redis_configuration::CACHE_NAMESPACE).await?;
    }
    Ok(())
}

pub async fn clear_namespace(redis: &mut ConnectionManager, namespace: &str) -> Result<(), Error> {
    let mut cursor = 0u64;
    loop {
        let (next, keys): (u64, Vec<String>) = redis::cmd("SCAN")
            .arg(cursor)
            .arg("MATCH")
            .arg(format!("{namespace}:*"))
            .arg("COUNT")
            .arg(1_000)
            .query_async(redis)
            .await?;
        if !keys.is_empty() {
            redis::cmd("UNLINK")
                .arg(keys)
                .query_async::<()>(redis)
                .await?;
        }
        cursor = next;
        if cursor == 0 {
            break;
        }
    }
    Ok(())
}

async fn ids(pool: &PgPool, kind: RecountType, after_id: i64) -> Result<Vec<i64>, sqlx::Error> {
    match kind {
        RecountType::Accounts => {
            sqlx::query_scalar(
                "SELECT id FROM accounts WHERE domain IS NULL AND id > $1 ORDER BY id LIMIT $2",
            )
            .bind(after_id)
            .bind(BATCH_SIZE)
            .fetch_all(pool)
            .await
        }
        RecountType::Statuses => {
            sqlx::query_scalar(
                "SELECT id FROM statuses WHERE deleted_at IS NULL AND id > $1 ORDER BY id LIMIT $2",
            )
            .bind(after_id)
            .bind(BATCH_SIZE)
            .fetch_all(pool)
            .await
        }
    }
}

async fn recount_account(pool: &PgPool, id: i64) -> Result<(), sqlx::Error> {
    sqlx::query(
        "WITH counts AS (\
           SELECT (SELECT count(*) FROM follows WHERE account_id=$1) AS following,\
                  (SELECT count(*) FROM follows WHERE target_account_id=$1) AS followers,\
                  (SELECT count(*) FROM statuses WHERE account_id=$1 AND deleted_at IS NULL \
                                                AND visibility <> 3) AS statuses\
         ) \
         UPDATE account_stats SET following_count=counts.following,\
           followers_count=counts.followers,statuses_count=counts.statuses,updated_at=now() \
         FROM counts WHERE account_id=$1 AND \
           (following_count,followers_count,statuses_count) IS DISTINCT FROM \
           (counts.following,counts.followers,counts.statuses)",
    )
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

async fn recount_status(pool: &PgPool, id: i64) -> Result<(), sqlx::Error> {
    sqlx::query(
        "WITH counts AS (\
           SELECT (SELECT count(*) FROM statuses WHERE in_reply_to_id=$1 \
                     AND deleted_at IS NULL AND visibility <> 3) AS replies,\
                  (SELECT count(*) FROM statuses WHERE reblog_of_id=$1 \
                     AND deleted_at IS NULL) AS reblogs,\
                  (SELECT count(*) FROM favourites WHERE status_id=$1) AS favourites,\
                  (SELECT count(*) FROM quotes WHERE quoted_status_id=$1 AND state=1) AS quotes\
         ) \
         UPDATE status_stats SET replies_count=counts.replies,reblogs_count=counts.reblogs,\
           favourites_count=counts.favourites,quotes_count=counts.quotes,updated_at=now() \
         FROM counts WHERE status_id=$1 AND \
           (replies_count,reblogs_count,favourites_count,quotes_count) IS DISTINCT FROM \
           (counts.replies,counts.reblogs,counts.favourites,counts.quotes)",
    )
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn recount(
    pool: &PgPool,
    kind: RecountType,
    concurrency: i64,
    verbose: bool,
) -> Result<Summary, Error> {
    if concurrency < 1 {
        return Err(Error::InvalidConcurrency);
    }
    let concurrency = usize::try_from(concurrency).map_err(|_| Error::InvalidConcurrency)?;
    let mut summary = Summary::default();
    let mut after_id = 0;

    loop {
        let batch = ids(pool, kind, after_id).await?;
        if batch.is_empty() {
            break;
        }
        after_id = batch[batch.len() - 1];
        let batch_len = batch.len();
        summary.processed += batch_len;
        let results = stream::iter(batch.into_iter().map(|id| {
            let pool = pool.clone();
            async move {
                if verbose {
                    eprintln!("Processing {id}");
                }
                let result = match kind {
                    RecountType::Accounts => recount_account(&pool, id).await,
                    RecountType::Statuses => recount_status(&pool, id).await,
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

    Ok(summary)
}

pub fn recount_message(summary: &Summary) -> String {
    format!("OK, recounted {} records", summary.processed)
}
