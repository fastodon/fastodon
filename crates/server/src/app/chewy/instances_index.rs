use serde_json::{json, Value};
use sqlx::PgPool;

use super::{index_settings, Preset};
use crate::error::AppResult;
use crate::models::instance::Instance;

pub fn settings(preset: Preset) -> Value {
    json!({
        "settings": {
            "index": index_settings(preset, "30s", None),
        },
    })
}

pub fn mappings() -> Value {
    json!({
        "date_detection": false,
        "properties": {
            "domain": { "type": "text", "index_prefixes": { "min_chars": 1, "max_chars": 5 } },
            "accounts_count": { "type": "long" },
        },
    })
}

pub async fn scope(pool: &PgPool) -> AppResult<Vec<Instance>> {
    Instance::searchable(pool).await
}

pub fn document(instance: &Instance) -> Value {
    json!({
        "domain": instance.domain,
        "accounts_count": instance.accounts_count,
    })
}
