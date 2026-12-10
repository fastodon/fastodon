use sqlx::PgPool;

use crate::error::AppResult;
use crate::models::concerns::attachmentable::Storage;
use crate::models::media_attachment::{MediaAttachmentRow, PROCESSING_COMPLETE};
use crate::support::paperclip::storage::Backend;

pub const META_KEYS: [&str; 4] = ["focus", "colors", "original", "small"];

const PROCESSING_IN_PROGRESS: i32 = 1;

const PROCESSING_FAILED: i32 = 3;

pub fn merged_meta(
    previous: Option<&serde_json::Value>,
    current: Option<&serde_json::Value>,
) -> serde_json::Value {
    let mut merged = serde_json::Map::new();
    for source in [previous, current].into_iter().flatten() {
        if let Some(map) = source.as_object() {
            for (key, value) in map {
                merged.insert(key.clone(), value.clone());
            }
        }
    }
    merged.retain(|key, _| META_KEYS.contains(&key.as_str()));
    serde_json::Value::Object(merged)
}

pub async fn perform(
    pool: &PgPool,
    storage: &Storage<'_>,
    backend: &Backend,
    media_attachment_id: i64,
    binaries: &crate::models::media_attachment::Binaries,
) -> AppResult<()> {
    let Some(row) = MediaAttachmentRow::find_by_id(pool, media_attachment_id).await? else {
        return Ok(());
    };

    set_processing(pool, row.id, PROCESSING_IN_PROGRESS).await?;

    let previous_meta = row.file_meta.clone();
    let reprocessed = row.reprocess_original(storage, backend, binaries).await?;

    let meta = merged_meta(
        previous_meta.as_ref(),
        reprocessed.as_ref().map(|done| &done.meta),
    );

    sqlx::query(
        "UPDATE media_attachments SET processing = $2, file_meta = $3, \
         type = COALESCE($4, type), file_content_type = COALESCE($5, file_content_type), \
         file_file_name = COALESCE($6, file_file_name), \
         file_file_size = COALESCE($7, file_file_size), \
         updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1",
    )
    .bind(row.id)
    .bind(PROCESSING_COMPLETE)
    .bind(meta)
    .bind(reprocessed.as_ref().map(|done| done.kind))
    .bind(
        reprocessed
            .as_ref()
            .and_then(|done| done.content_type.clone()),
    )
    .bind(reprocessed.as_ref().and_then(|done| done.file_name.clone()))
    .bind(reprocessed.as_ref().and_then(|done| done.file_size))
    .execute(pool)
    .await?;

    Ok(())
}

pub async fn retries_exhausted(pool: &PgPool, media_attachment_id: i64) -> AppResult<()> {
    if MediaAttachmentRow::find_by_id(pool, media_attachment_id)
        .await?
        .is_none()
    {
        return Ok(());
    }
    set_processing(pool, media_attachment_id, PROCESSING_FAILED).await
}

async fn set_processing(pool: &PgPool, id: i64, processing: i32) -> AppResult<()> {
    sqlx::query(
        "UPDATE media_attachments SET processing = $2, updated_at = (now() AT TIME ZONE 'UTC') \
         WHERE id = $1",
    )
    .bind(id)
    .bind(processing)
    .execute(pool)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_reprocessed_meta_wins_and_only_the_four_keys_survive() {
        let previous =
            json!({ "focus": { "x": 0.1, "y": 0.2 }, "original": { "width": 1 }, "extra": 1 });
        let current = json!({ "original": { "width": 2 }, "small": { "width": 3 }, "other": 4 });
        assert_eq!(
            merged_meta(Some(&previous), Some(&current)),
            json!({
                "focus": { "x": 0.1, "y": 0.2 },
                "original": { "width": 2 },
                "small": { "width": 3 },
            })
        );
    }
}
