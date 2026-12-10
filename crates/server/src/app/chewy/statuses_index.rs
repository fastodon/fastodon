use serde_json::{json, Value};
use sqlx::PgPool;

use super::{index_settings, status_properties, statuses_analysis, Preset};
use crate::error::AppResult;
use crate::models::status::StatusRow;

pub fn settings(preset: Preset) -> Value {
    json!({
        "settings": {
            "index": index_settings(preset, "30s", Some(5)),
            "analysis": statuses_analysis(),
        },
    })
}

pub fn mappings() -> Value {
    json!({
        "date_detection": false,
        "properties": status_properties(true),
    })
}

pub async fn scope(pool: &PgPool, ids: Option<&[i64]>) -> AppResult<Vec<StatusRow>> {
    let ids = sqlx::query_scalar::<_, i64>(
        "SELECT id FROM statuses \
         WHERE deleted_at IS NULL AND reblog_of_id IS NULL \
           AND ($1::bigint[] IS NULL OR id=ANY($1)) ORDER BY id",
    )
    .bind(ids)
    .fetch_all(pool)
    .await?;
    StatusRow::find_by_ids(pool, &ids).await
}

pub async fn document(pool: &PgPool, status: &StatusRow) -> AppResult<Option<Value>> {
    let searchable_by =
        crate::models::concerns::status::search_concern::searchable_by(pool, status.id).await?;
    if searchable_by.is_empty() {
        return Ok(None);
    }
    Ok(Some(
        super::status_document::compose_with_searchable_by(pool, status, searchable_by).await?,
    ))
}
