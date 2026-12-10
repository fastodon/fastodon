use chrono::Utc;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::chewy::{importer, Index};
use crate::config::chewy::Elasticsearch;

pub const IMPORT_BATCH_SIZE: usize = 1_000;
pub const SCAN_BATCH_SIZE: usize = 10 * IMPORT_BATCH_SIZE;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Redis(#[from] redis::RedisError),
    #[error(transparent)]
    Import(#[from] importer::Error),
    #[error("invalid queued index identifier: {0}")]
    InvalidIdentifier(String),
}

pub async fn perform(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    elasticsearch: &Elasticsearch,
) -> Result<(), Error> {
    if !elasticsearch.enabled {
        return Ok(());
    }
    for index in Index::SCHEDULED {
        drain_index(pool, redis, elasticsearch, index).await?;
    }
    Ok(())
}

async fn drain_index(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    elasticsearch: &Elasticsearch,
    index: Index,
) -> Result<(), Error> {
    let key = index.queue_key();
    let mut cursor = 0_u64;
    loop {
        let (next_cursor, members): (u64, Vec<String>) = redis::cmd("SSCAN")
            .arg(&key)
            .arg(cursor)
            .arg("COUNT")
            .arg(SCAN_BATCH_SIZE)
            .query_async(redis)
            .await?;
        for members in members.chunks(IMPORT_BATCH_SIZE) {
            let ids = members
                .iter()
                .map(|id| {
                    id.parse::<i64>()
                        .map_err(|_| Error::InvalidIdentifier(id.clone()))
                })
                .collect::<Result<Vec<_>, _>>()?;
            importer::import_ids(pool, redis, elasticsearch, index, &ids, Utc::now()).await?;
            let _: usize = redis::cmd("SREM")
                .arg(&key)
                .arg(members)
                .query_async(redis)
                .await?;
        }
        if next_cursor == 0 {
            break;
        }
        cursor = next_cursor;
    }
    Ok(())
}
