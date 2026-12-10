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
        "properties": status_properties(false),
    })
}

pub async fn scope(pool: &PgPool, ids: Option<&[i64]>) -> AppResult<Vec<StatusRow>> {
    let ids = sqlx::query_scalar::<_, i64>(
        "SELECT statuses.id FROM statuses \
         JOIN accounts ON accounts.id=statuses.account_id \
         WHERE statuses.deleted_at IS NULL AND statuses.reblog_of_id IS NULL \
           AND statuses.visibility=0 AND accounts.indexable=TRUE \
           AND ($1::bigint[] IS NULL OR statuses.id=ANY($1)) \
         ORDER BY statuses.id",
    )
    .bind(ids)
    .fetch_all(pool)
    .await?;
    StatusRow::find_by_ids(pool, &ids).await
}

pub async fn document(pool: &PgPool, status: &StatusRow) -> AppResult<Value> {
    super::status_document::compose(pool, status, false).await
}
