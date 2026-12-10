use serde_json::{json, Value};
use sqlx::PgPool;

use super::{index_settings, Preset};
use crate::error::AppResult;
use crate::models::account::AccountRow;

pub fn settings(preset: Preset) -> Value {
    json!({
        "settings": {
            "index": index_settings(preset, "30s", None),
            "analysis": {
                "tokenizer": {
                    "edge_ngram": { "type": "edge_ngram", "min_gram": 1, "max_gram": 15 },
                },
                "filter": {
                    "english_stop": { "type": "stop", "stopwords": "_english_" },
                    "english_stemmer": { "type": "stemmer", "language": "english" },
                    "english_possessive_stemmer": { "type": "stemmer", "language": "possessive_english" },
                    "word_joiner": { "type": "shingle", "output_unigrams": true, "token_separator": "" },
                },
                "analyzer": {
                    "natural": {
                        "tokenizer": "standard",
                        "filter": [
                            "lowercase",
                            "asciifolding",
                            "cjk_width",
                            "elision",
                            "english_possessive_stemmer",
                            "english_stop",
                            "english_stemmer",
                        ],
                    },
                    "verbatim": {
                        "tokenizer": "standard",
                        "filter": ["lowercase", "asciifolding", "cjk_width"],
                    },
                    "word_join_analyzer": {
                        "type": "custom",
                        "tokenizer": "standard",
                        "filter": ["lowercase", "asciifolding", "cjk_width", "word_joiner"],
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
            "id": { "type": "long" },
            "following_count": { "type": "long" },
            "followers_count": { "type": "long" },
            "properties": { "type": "keyword" },
            "last_status_at": { "type": "date" },
            "display_name": {
                "type": "text",
                "analyzer": "verbatim",
                "fields": {
                    "edge_ngram": { "type": "text", "analyzer": "edge_ngram", "search_analyzer": "verbatim" },
                },
            },
            "username": {
                "type": "text",
                "analyzer": "verbatim",
                "fields": {
                    "edge_ngram": { "type": "text", "analyzer": "edge_ngram", "search_analyzer": "verbatim" },
                },
            },
            "text": {
                "type": "text",
                "analyzer": "verbatim",
                "fields": {
                    "stemmed": { "type": "text", "analyzer": "natural" },
                },
            },
        },
    })
}

pub async fn scope(pool: &PgPool, ids: Option<&[i64]>) -> AppResult<Vec<AccountRow>> {
    let ids = sqlx::query_scalar::<_, i64>(
        "SELECT accounts.id FROM accounts \
         LEFT JOIN users ON users.account_id=accounts.id \
         WHERE accounts.suspended_at IS NULL AND accounts.requested_deletion_at IS NULL AND accounts.moved_to_account_id IS NULL \
           AND (accounts.domain IS NOT NULL OR (users.approved=TRUE AND users.confirmed_at IS NOT NULL)) \
           AND ($1::bigint[] IS NULL OR accounts.id=ANY($1)) \
         ORDER BY accounts.id",
    )
    .bind(ids)
    .fetch_all(pool)
    .await?;
    crate::models::account::find_by_ids(pool, &ids).await
}

pub async fn document(pool: &PgPool, account: &AccountRow) -> AppResult<Value> {
    let stat = crate::models::account_stat::AccountStat::find_by_account(pool, account.id).await?;
    let following_count = stat.as_ref().map_or(0, |stat| stat.following_count());
    let followers_count = stat.as_ref().map_or(0, |stat| stat.followers_count());
    let last_status_at = stat
        .and_then(|stat| stat.last_status_at)
        .unwrap_or(account.created_at);
    let verified = account.fields().iter().any(|field| field.is_verified());
    let decision = account.decision(false);
    Ok(json!({
        "id": account.id,
        "following_count": following_count,
        "followers_count": followers_count,
        "properties": decision.searchable_properties(verified),
        "last_status_at": super::concerns::datetime_clamping_concern::json_time(last_status_at),
        "display_name": account.display_name,
        "username": match &account.domain {
            Some(domain) => format!("{}@{domain}", account.username),
            None => account.username.clone(),
        },
        "text": decision.searchable_text(),
    }))
}
