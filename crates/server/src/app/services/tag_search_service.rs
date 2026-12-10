use sqlx::PgPool;

use crate::error::AppResult;
use crate::models::tag::{SearchOptions, TagRow};

pub async fn call(
    pool: &PgPool,
    query: &str,
    limit: i64,
    offset: i64,
    options: SearchOptions,
    elasticsearch_enabled: bool,
) -> AppResult<Vec<TagRow>> {
    let query = query
        .trim_matches(|c: char| c.is_ascii_whitespace() || c == '\0')
        .strip_prefix('#')
        .map_or_else(
            || {
                query
                    .trim_matches(|c: char| c.is_ascii_whitespace() || c == '\0')
                    .to_owned()
            },
            str::to_owned,
        );

    if elasticsearch_enabled {
        if let Some(results) = from_elasticsearch(pool, &query, limit, offset, options).await? {
            return ensure_exact_match(pool, &query, offset, results).await;
        }
    }

    TagRow::search_for(pool, Some(&query), limit, offset, options).await
}

pub fn elasticsearch_request_body(
    query: &str,
    limit: i64,
    offset: i64,
    options: SearchOptions,
) -> serde_json::Value {
    let scored = serde_json::json!({
        "function_score": {
            "query": {
                "multi_match": {
                    "query": query,
                    "fields": ["name.edge_ngram", "name"],
                    "type": "most_fields",
                    "operator": "and",
                },
            },
            "functions": [
                {
                    "field_value_factor": {
                        "field": "usage",
                        "modifier": "log2p",
                        "missing": 0,
                    },
                },
                {
                    "gauss": {
                        "last_status_at": {
                            "scale": "7d",
                            "offset": "14d",
                            "decay": 0.5,
                        },
                    },
                },
            ],
            "boost_mode": "multiply",
        },
    });
    let query = if options.exclude_unreviewed {
        serde_json::json!({
            "bool": {
                "must": scored,
                "filter": {
                    "bool": {
                        "should": [
                            { "term": { "reviewed": { "value": true } } },
                            { "match": { "name": { "query": query } } },
                        ],
                    },
                },
            },
        })
    } else {
        scored
    };
    serde_json::json!({
        "query": query,
        "size": limit,
        "from": offset,
    })
}

async fn from_elasticsearch(
    pool: &PgPool,
    query: &str,
    limit: i64,
    offset: i64,
    options: SearchOptions,
) -> AppResult<Option<Vec<TagRow>>> {
    let body = elasticsearch_request_body(query, limit, offset, options);
    let elasticsearch = crate::config::chewy::Elasticsearch::from_process();
    let ids = match elasticsearch
        .search_ids(
            &elasticsearch.index_name(crate::app::chewy::Index::Tags.base_name()),
            &body,
        )
        .await
    {
        Ok(ids) => ids,
        Err(_) => return Ok(None),
    };
    if ids.is_empty() {
        return Ok(Some(Vec::new()));
    }
    let rows = sqlx::query_as::<_, TagRow>(sqlx::AssertSqlSafe(format!(
        "SELECT {} FROM tags WHERE id=ANY($1)",
        crate::models::tag::COLUMNS
    )))
    .bind(&ids)
    .fetch_all(pool)
    .await?;
    let by_id = rows
        .into_iter()
        .map(|tag| (tag.id, tag))
        .collect::<std::collections::HashMap<_, _>>();
    Ok(Some(
        ids.into_iter()
            .filter_map(|id| by_id.get(&id).cloned())
            .collect(),
    ))
}

pub async fn ensure_exact_match(
    pool: &PgPool,
    query: &str,
    offset: i64,
    mut results: Vec<TagRow>,
) -> AppResult<Vec<TagRow>> {
    if offset != 0 {
        return Ok(results);
    }

    let normalized = crate::models::tag::normalize_name(query);

    let position = results
        .iter()
        .position(|tag| crate::vendor::ruby_string::downcase(&tag.name) == normalized);

    let exact = match position {
        Some(index) => Some(results.remove(index)),
        None => TagRow::find_normalized(pool, &normalized).await?,
    };

    if let Some(exact) = exact {
        results.insert(0, exact);
    }

    Ok(results)
}
