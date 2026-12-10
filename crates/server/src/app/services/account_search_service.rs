use crate::vendor::ruby_string::is_blank;
use std::sync::OnceLock;

use crate::app::services::activitypub_context::Context;
use crate::app::services::resolve_account_service;
use crate::app::workers;
use crate::error::AppResult;
use crate::models::account::{self, AccountRow};
use crate::models::concerns::attachmentable::Storage;

pub const MIN_QUERY_LENGTH: usize = 3;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Options {
    pub limit: i64,
    pub offset: i64,
    pub resolve: bool,
    pub following: bool,
    pub use_searchable_text: bool,
    pub query_fasp: bool,
}

fn mention_only_regex() -> &'static fancy_regex::Regex {
    static REGEX: OnceLock<fancy_regex::Regex> = OnceLock::new();
    REGEX.get_or_init(|| {
        fancy_regex::Regex::new(&format!(
            "(?i)\\A{}\\z",
            crate::models::account::mention_re_pattern()
        ))
        .expect("MENTION_ONLY_RE compiles")
    })
}

pub fn username_complete(query: &str) -> bool {
    query.contains('@')
        && mention_only_regex()
            .is_match(&format!("@{query}"))
            .unwrap_or(false)
}

pub async fn call(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    query: &str,
    account: Option<&AccountRow>,
    options: &Options,
) -> AppResult<Vec<i64>> {
    let query =
        query.trim_matches(|character: char| character.is_ascii_whitespace() || character == '\0');
    let query = query.strip_prefix('@').unwrap_or(query);
    if options.query_fasp {
        workers::perform_async(
            context.redis,
            workers::fasp_account_search(),
            vec![serde_json::json!(query)],
        )
        .await?;
    }

    if is_blank(query) || options.limit < 1 {
        return Ok(Vec::new());
    }

    let split: Vec<&str> = query.split('@').collect();
    let query_username = split.first().copied().unwrap_or_default();
    let query_domain = if split.len() == 1 {
        None
    } else {
        split.last().copied()
    };
    let domain_is_local = context.tag_manager.local_domain(query_domain);

    let parsed = ParsedQuery {
        text: query,
        username: query_username,
        domain: query_domain,
        domain_is_local,
    };
    let exact = exact_match(context, storage, parsed, account, options).await?;

    let limit_for_non_exact_results =
        if account.is_none() && query.chars().count() < MIN_QUERY_LENGTH {
            0
        } else if exact.is_some() {
            options.limit - 1
        } else {
            options.limit
        };

    let terms = if domain_is_local {
        query_username
    } else {
        query
    };

    let mut results = Vec::new();
    if let Some(exact) = exact {
        results.push(exact);
    }

    if limit_for_non_exact_results > 0 {
        let found = if crate::config::chewy::enabled_from_process() {
            from_elasticsearch(
                context.pool,
                terms,
                account,
                options,
                limit_for_non_exact_results,
            )
            .await?
        } else {
            None
        };
        let found = match found {
            Some(found) => found,
            None => match account {
                Some(account) => account::advanced_search_for(
                    context.pool,
                    terms,
                    account.id,
                    limit_for_non_exact_results,
                    options.following,
                    options.offset,
                )
                .await
                .map_err(crate::error::AppError::Db)?,
                None => account::search_for(
                    context.pool,
                    terms,
                    limit_for_non_exact_results,
                    options.offset,
                )
                .await
                .map_err(crate::error::AppError::Db)?,
            },
        };
        results.extend(found);
    }

    let mut seen = std::collections::HashSet::new();
    Ok(results.into_iter().filter(|id| seen.insert(*id)).collect())
}

pub fn elasticsearch_request_body(
    query: &str,
    account_present: bool,
    following_ids: Vec<i64>,
    options: &Options,
    limit: i64,
) -> serde_json::Value {
    let core_query = if options.use_searchable_text {
        serde_json::json!({
            "dis_max": {
                "queries": [
                    { "match": { "username": { "query": query, "analyzer": "word_join_analyzer" } } },
                    { "match": { "display_name": { "query": query, "analyzer": "word_join_analyzer" } } },
                    {
                        "multi_match": {
                            "query": query,
                            "type": "best_fields",
                            "fields": ["text", "text.*"],
                            "operator": "and",
                        },
                    },
                ],
                "tie_breaker": 0.5,
            },
        })
    } else {
        serde_json::json!({
            "dis_max": {
                "queries": [
                    {
                        "multi_match": {
                            "query": query,
                            "type": "most_fields",
                            "fields": ["username", "username.*"],
                        },
                    },
                    {
                        "multi_match": {
                            "query": query,
                            "type": "most_fields",
                            "fields": ["display_name", "display_name.*"],
                        },
                    },
                ],
            },
        })
    };
    let must = if account_present && options.following {
        vec![
            core_query,
            serde_json::json!({ "terms": { "id": following_ids } }),
        ]
    } else {
        vec![core_query]
    };
    let should = if account_present && !options.following {
        vec![serde_json::json!({
            "terms": { "id": following_ids, "boost": 100 },
        })]
    } else {
        Vec::new()
    };
    serde_json::json!({
        "query": {
            "bool": {
                "must": {
                    "function_score": {
                        "query": {
                            "bool": {
                                "must": must,
                                "must_not": [],
                            },
                        },
                        "functions": [{
                            "script_score": {
                                "script": {
                                    "source": "Math.log10((Math.max(doc['followers_count'].value, 0) + 1))",
                                },
                            },
                        }],
                    },
                },
                "should": should,
            },
        },
        "size": limit,
        "from": options.offset,
    })
}

async fn from_elasticsearch(
    pool: &sqlx::PgPool,
    query: &str,
    account: Option<&AccountRow>,
    options: &Options,
    limit: i64,
) -> AppResult<Option<Vec<i64>>> {
    let following_ids = if let Some(account) = account {
        let mut ids: Vec<i64> = sqlx::query_scalar(
            "SELECT target_account_id FROM follows WHERE account_id=$1 ORDER BY id",
        )
        .bind(account.id)
        .fetch_all(pool)
        .await?;
        ids.push(account.id);
        ids
    } else {
        Vec::new()
    };
    let mut body =
        elasticsearch_request_body(query, account.is_some(), following_ids, options, limit);
    if let Some(object) = body.as_object_mut() {
        object.insert(
            "timeout".to_owned(),
            serde_json::Value::String(
                std::env::var("ES_QUERY_TIMEOUT").unwrap_or_else(|_| "10s".to_owned()),
            ),
        );
    }
    let elasticsearch = crate::config::chewy::Elasticsearch::from_process();
    match elasticsearch
        .search_ids(
            &elasticsearch.index_name(crate::app::chewy::Index::Accounts.base_name()),
            &body,
        )
        .await
    {
        Ok(ids) => Ok(Some(ids)),
        Err(_) => Ok(None),
    }
}

#[derive(Debug, Clone, Copy)]
struct ParsedQuery<'a> {
    text: &'a str,
    username: &'a str,
    domain: Option<&'a str>,
    domain_is_local: bool,
}

async fn exact_match(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    parsed: ParsedQuery<'_>,
    account: Option<&AccountRow>,
    options: &Options,
) -> AppResult<Option<i64>> {
    let ParsedQuery {
        text: query,
        username: query_username,
        domain: query_domain,
        domain_is_local,
    } = parsed;
    if options.offset != 0 || !username_complete(query) {
        return Ok(None);
    }

    let found = if options.resolve {
        resolve_account_service::call(
            context,
            storage,
            query,
            &resolve_account_service::Options::default(),
        )
        .await?
        .unwrap_or(None)
    } else if domain_is_local {
        account::find_local(context.pool, query_username).await?
    } else {
        account::find_remote(context.pool, query_username, query_domain).await?
    };

    let Some(found) = found else {
        return Ok(None);
    };

    if let Some(account) = account {
        if options.following && !account.is_following(context.pool, None, found.id).await? {
            return Ok(None);
        }
    }

    Ok(Some(found.id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_complete_handle_needs_both_halves() {
        assert!(username_complete("alice@example.com"));
        assert!(!username_complete("alice"));
        assert!(!username_complete("alice@"));
        assert!(!username_complete("ali ce@example.com"));
    }
}
