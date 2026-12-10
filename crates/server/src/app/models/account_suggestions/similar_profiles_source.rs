use sqlx::PgPool;

use super::source::BASE_ACCOUNT_SCOPE;
use crate::config::chewy::Elasticsearch;
use crate::error::{AppError, AppResult};

pub const KEY: &str = "similar_to_recently_followed";

pub const RECENTLY_FOLLOWED_LIMIT: i64 = 5;

pub const FOLLOWERS_SCORE_SCRIPT: &str =
    "Math.log10((Math.max(doc['followers_count'].value, 0) + 1))";

pub async fn recently_followed_account_ids(pool: &PgPool, account_id: i64) -> AppResult<Vec<i64>> {
    Ok(sqlx::query_scalar(
        "SELECT target_account_id FROM follows WHERE account_id = $1 \
         ORDER BY id DESC LIMIT $2",
    )
    .bind(account_id)
    .bind(RECENTLY_FOLLOWED_LIMIT)
    .fetch_all(pool)
    .await?)
}

pub async fn following_ids(pool: &PgPool, account_id: i64) -> AppResult<Vec<i64>> {
    let mut ids = sqlx::query_scalar("SELECT target_account_id FROM follows WHERE account_id = $1")
        .bind(account_id)
        .fetch_all(pool)
        .await?;
    ids.push(account_id);
    Ok(ids)
}

pub fn query(
    index: &str,
    recently_followed_ids: &[i64],
    following_ids: &[i64],
    limit: i64,
) -> serde_json::Value {
    serde_json::json!({
        "size": limit,
        "query": {
            "bool": {
                "must": {
                    "function_score": {
                        "query": {
                            "bool": {
                                "must": [
                                    {
                                        "more_like_this": {
                                            "fields": ["text", "text.stemmed"],
                                            "like": recently_followed_ids.iter().map(|id| {
                                                serde_json::json!({ "_index": index, "_id": id })
                                            }).collect::<Vec<_>>()
                                        }
                                    },
                                    { "term": { "properties": "discoverable" } }
                                ],
                                "must_not": [
                                    { "terms": { "id": following_ids } },
                                    { "term": { "properties": "bot" } }
                                ]
                            }
                        },
                        "functions": [
                            {
                                "script_score": {
                                    "script": { "source": FOLLOWERS_SCORE_SCRIPT }
                                }
                            }
                        ]
                    }
                },
                "should": {
                    "term": {
                        "properties": { "value": "verified", "boost": 2 }
                    }
                }
            }
        }
    })
}

pub async fn get(
    pool: &PgPool,
    account_id: i64,
    excluded_ids: &[i64],
    excluded_domains: &[String],
    elasticsearch: &Elasticsearch,
    limit: i64,
) -> AppResult<Vec<(i64, &'static str)>> {
    if !elasticsearch.enabled {
        return Ok(Vec::new());
    }

    let recently_followed_ids = recently_followed_account_ids(pool, account_id).await?;
    if recently_followed_ids.is_empty() {
        return Ok(Vec::new());
    }
    let following_ids = following_ids(pool, account_id).await?;
    let index = elasticsearch.index_name("accounts");
    let ids_from_search = match elasticsearch
        .search_ids(
            &index,
            &query(&index, &recently_followed_ids, &following_ids, limit),
        )
        .await
    {
        Ok(ids) => ids,
        Err(error) if error.is_connection_failed() => return Ok(Vec::new()),
        Err(error) => return Err(AppError::Internal(error.to_string())),
    };
    if ids_from_search.is_empty() {
        return Ok(Vec::new());
    }

    let sql = format!("{BASE_ACCOUNT_SCOPE} AND accounts.id = ANY($4)");

    Ok(sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(&*sql))
        .bind(account_id)
        .bind(excluded_ids)
        .bind(excluded_domains)
        .bind(&ids_from_search)
        .fetch_all(pool)
        .await?
        .into_iter()
        .map(|id| (id, KEY))
        .collect())
}
