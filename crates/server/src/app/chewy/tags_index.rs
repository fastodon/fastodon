use chrono::{DateTime, Days, Utc};
use redis::aio::ConnectionManager;
use serde_json::{json, Value};
use sqlx::PgPool;

use super::{index_settings, Preset};
use crate::error::AppResult;
use crate::models::tag::TagRow;

pub fn settings(preset: Preset) -> Value {
    json!({
        "settings": {
            "index": index_settings(preset, "30s", None),
            "analysis": {
                "tokenizer": {
                    "edge_ngram": { "type": "edge_ngram", "min_gram": 2, "max_gram": 15 },
                },
                "analyzer": {
                    "content": {
                        "tokenizer": "keyword",
                        "filter": ["word_delimiter_graph", "lowercase", "asciifolding", "cjk_width"],
                    },
                    "edge_ngram": {
                        "tokenizer": "edge_ngram",
                        "filter": ["lowercase", "asciifolding", "cjk_width"],
                    },
                },
            },
        },
    })
}

pub fn mappings() -> Value {
    json!({
        "date_detection": false,
        "properties": {
            "name": {
                "type": "text",
                "analyzer": "content",
                "fields": {
                    "edge_ngram": { "type": "text", "analyzer": "edge_ngram", "search_analyzer": "content" },
                },
            },
            "reviewed": { "type": "boolean" },
            "usage": { "type": "long" },
            "last_status_at": { "type": "date" },
        },
    })
}

pub async fn scope(pool: &PgPool, ids: Option<&[i64]>) -> AppResult<Vec<TagRow>> {
    Ok(sqlx::query_as::<_, TagRow>(sqlx::AssertSqlSafe(format!(
        "SELECT {} FROM tags \
         WHERE (listable=TRUE OR listable IS NULL) AND LENGTH(name)<=512 \
           AND ($1::bigint[] IS NULL OR id=ANY($1)) \
         ORDER BY id",
        crate::models::tag::COLUMNS
    )))
    .bind(ids)
    .fetch_all(pool)
    .await?)
}

pub async fn document(
    redis: &mut ConnectionManager,
    tag: &TagRow,
    now: DateTime<Utc>,
) -> AppResult<Value> {
    let end = now.date_naive();
    let start = end.checked_sub_days(Days::new(6)).unwrap();
    let usage = tag
        .history()
        .aggregate((0..=6).map(|offset| start.checked_add_days(Days::new(offset)).unwrap()))
        .accounts(redis)
        .await?;
    Ok(json!({
        "name": tag.display_name(),
        "reviewed": tag.reviewed_at.is_some(),
        "usage": usage,
        "last_status_at": super::concerns::datetime_clamping_concern::json_time(
            tag.last_status_at.unwrap_or(tag.created_at)
        ),
    }))
}
