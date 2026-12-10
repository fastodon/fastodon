use chrono::{DateTime, Duration, Utc};
use sqlx::PgPool;

use super::BATCH_SIZE;
use crate::error::AppError;
use crate::models::backup::{self, Backup};
use crate::models::concerns::attachmentable::Storage;
use crate::support::paperclip::attachment::Options;
use crate::support::paperclip::storage::Backend;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    App(#[from] AppError),
    #[error(transparent)]
    Database(#[from] sqlx::Error),
}

pub async fn backups_past_retention_period(
    pool: &PgPool,
    created_before: DateTime<Utc>,
    after_id: i64,
) -> Result<Vec<Backup>, sqlx::Error> {
    sqlx::query_as::<_, Backup>(sqlx::AssertSqlSafe(format!(
        "SELECT {} FROM backups WHERE created_at < $1 AND id > $3 ORDER BY id LIMIT $2",
        backup::COLUMNS
    )))
    .bind(created_before.naive_utc())
    .bind(BATCH_SIZE)
    .bind(after_id)
    .fetch_all(pool)
    .await
}

pub async fn perform(
    pool: &PgPool,
    options: &Options,
    backend: &Backend,
    retention_period: Option<Duration>,
    now: DateTime<Utc>,
) -> Result<u64, Error> {
    let Some(retention_period) = retention_period else {
        return Ok(0);
    };
    let Some(created_before) = now.checked_sub_signed(retention_period) else {
        return Ok(0);
    };
    let mut destroyed = 0;
    let mut after_id = 0;

    loop {
        let batch = backups_past_retention_period(pool, created_before, after_id).await?;
        if batch.is_empty() {
            break;
        }
        after_id = batch[batch.len() - 1].id;
        for record in &batch {
            let storage = Storage {
                options,
                store: backend,
            };
            record.destroy(pool, &storage).await?;
            destroyed += 1;
        }
        if batch.len() < BATCH_SIZE as usize {
            break;
        }
    }

    Ok(destroyed)
}
