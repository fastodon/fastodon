use chrono::{DateTime, Duration, Utc};
use sqlx::PgPool;

use super::BATCH_SIZE;
use crate::app::lib::attachment_batch::{AttachedRecord, AttachmentBatch};
use crate::config::Env;
use crate::error::AppResult;
use crate::models::media_attachment::MediaAttachmentRow;
use crate::support::paperclip::attachment::Options;
use crate::support::paperclip::storage::Backend;

pub const TTL_DAYS: i64 = 1;

pub async fn orphaned(
    pool: &PgPool,
    created_before: DateTime<Utc>,
    after_id: i64,
) -> AppResult<Vec<MediaAttachmentRow>> {
    Ok(
        sqlx::query_as::<_, MediaAttachmentRow>(sqlx::AssertSqlSafe(format!(
            "SELECT {} FROM media_attachments \
         WHERE status_id IS NULL AND scheduled_status_id IS NULL \
           AND created_at < $1 AND id > $3 \
         ORDER BY id LIMIT $2",
            crate::models::media_attachment::COLUMNS
        )))
        .bind(created_before.naive_utc())
        .bind(BATCH_SIZE)
        .bind(after_id)
        .fetch_all(pool)
        .await?,
    )
}

pub async fn cached_past_retention_period(
    pool: &PgPool,
    before: DateTime<Utc>,
    after_id: i64,
) -> AppResult<Vec<MediaAttachmentRow>> {
    Ok(
        sqlx::query_as::<_, MediaAttachmentRow>(sqlx::AssertSqlSafe(format!(
            "SELECT {} FROM media_attachments \
         WHERE remote_url <> '' AND file_file_name IS NOT NULL \
           AND created_at < $1 AND updated_at < $1 AND id > $3 \
         ORDER BY id LIMIT $2",
            crate::models::media_attachment::COLUMNS
        )))
        .bind(before.naive_utc())
        .bind(BATCH_SIZE)
        .bind(after_id)
        .fetch_all(pool)
        .await?,
    )
}

pub async fn perform(
    pool: &PgPool,
    options: &Options,
    env: &Env,
    backend: &Backend,
    retention_period: Option<Duration>,
    now: DateTime<Utc>,
) -> AppResult<(u64, u64)> {
    let deleted = sweep(
        pool,
        options,
        env,
        backend,
        now - Duration::days(TTL_DAYS),
        false,
    )
    .await?;
    let cleared = match retention_period.and_then(|period| now.checked_sub_signed(period)) {
        Some(before) => sweep(pool, options, env, backend, before, true).await?,
        None => 0,
    };
    Ok((deleted, cleared))
}

async fn sweep(
    pool: &PgPool,
    options: &Options,
    env: &Env,
    backend: &Backend,
    before: DateTime<Utc>,
    cached: bool,
) -> AppResult<u64> {
    let mut total = 0;
    let mut after_id = 0;
    loop {
        let batch = if cached {
            cached_past_retention_period(pool, before, after_id).await?
        } else {
            orphaned(pool, before, after_id).await?
        };
        if batch.is_empty() {
            break;
        }
        after_id = batch[batch.len() - 1].id;
        let records: Vec<&dyn AttachedRecord> =
            batch.iter().map(|row| row as &dyn AttachedRecord).collect();
        match AttachmentBatch::new("MediaAttachment", &records, options, env) {
            Ok(attachments) => {
                let outcome = if cached {
                    attachments.clear(pool, backend).await
                } else {
                    attachments.delete(pool, backend).await
                };
                match outcome {
                    Ok(count) => total += count,
                    Err(error) => {
                        tracing::error!(%error, "Skipping batch while removing media attachments");
                    }
                }
            }
            Err(error) => {
                tracing::error!(%error, "Skipping batch while removing media attachments");
            }
        }
        if batch.len() < BATCH_SIZE as usize {
            break;
        }
    }
    Ok(total)
}
