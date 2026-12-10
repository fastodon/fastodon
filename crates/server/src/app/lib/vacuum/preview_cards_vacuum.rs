use chrono::{DateTime, Utc};
use sqlx::PgPool;

use super::BATCH_SIZE;
use crate::app::lib::attachment_batch::{AttachedRecord, AttachmentBatch};
use crate::config::Env;
use crate::error::AppResult;
use crate::models::preview_card::PreviewCard;
use crate::support::paperclip::attachment::Options;
use crate::support::paperclip::storage::Backend;

pub async fn cached_past_retention_period(
    pool: &PgPool,
    updated_before: DateTime<Utc>,
    after_id: i64,
) -> AppResult<Vec<PreviewCard>> {
    Ok(
        sqlx::query_as::<_, PreviewCard>(sqlx::AssertSqlSafe(format!(
            "SELECT {} FROM preview_cards \
         WHERE image_file_name IS NOT NULL AND image_file_name <> '' \
           AND updated_at < $1 AND id > $3 \
         ORDER BY id LIMIT $2",
            crate::models::preview_card::CARD_COLUMNS
        )))
        .bind(updated_before.naive_utc())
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
    retention_period: Option<chrono::Duration>,
    now: DateTime<Utc>,
) -> AppResult<u64> {
    let Some(retention_period) = retention_period else {
        return Ok(0);
    };
    let Some(updated_before) = now.checked_sub_signed(retention_period) else {
        return Ok(0);
    };
    let mut cleared = 0;
    let mut after_id = 0;

    loop {
        let batch = cached_past_retention_period(pool, updated_before, after_id).await?;
        if batch.is_empty() {
            break;
        }
        after_id = batch[batch.len() - 1].id;
        let records: Vec<&dyn AttachedRecord> = batch
            .iter()
            .map(|card| card as &dyn AttachedRecord)
            .collect();
        match AttachmentBatch::new("PreviewCard", &records, options, env) {
            Ok(attachments) => match attachments.clear(pool, backend).await {
                Ok(count) => cleared += count,
                Err(error) => {
                    tracing::error!(%error, "Skipping batch while removing cached preview cards");
                }
            },
            Err(error) => {
                tracing::error!(%error, "Skipping batch while removing cached preview cards");
            }
        }
        if batch.len() < BATCH_SIZE as usize {
            break;
        }
    }

    Ok(cleared)
}
