use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use sqlx::PgPool;

use crate::app::lib::search_query_parser::Node;
use crate::app::lib::search_query_transformer::{Context, Json, SearchRequest, Transformer};
use crate::error::AppResult;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Options {
    pub limit: i64,
    pub offset: i64,
    pub account_id: Option<i64>,
    pub min_id: Option<i64>,
    pub max_id: Option<i64>,
}

pub async fn expanded_query(
    pool: &PgPool,
    query: Option<&str>,
    options: &Options,
) -> AppResult<String> {
    let base = query
        .unwrap_or_default()
        .trim_matches(|c: char| c.is_ascii_whitespace() || c == '\0')
        .to_owned();

    let mut syntax_options: Vec<String> = Vec::new();

    if let Some(account_id) = options.account_id {
        let account = crate::models::account::find(pool, account_id).await?;
        syntax_options.push(format!("from:@{}", account.acct()));
    }

    if let Some(min_id) = options.min_id {
        syntax_options.push(format!("after:\"{}\"", iso8601(min_id)));
    }

    if let Some(max_id) = options.max_id {
        syntax_options.push(format!("before:\"{}\"", iso8601(max_id)));
    }

    if syntax_options.is_empty() {
        return Ok(base);
    }

    Ok(format!("{base} {}", syntax_options.join(" "))
        .trim_matches(|c: char| c.is_ascii_whitespace() || c == '\0')
        .to_owned())
}

fn iso8601(id: i64) -> String {
    chrono::DateTime::from_timestamp(crate::support::mastodon::snowflake::to_time_seconds(id), 0)
        .unwrap_or_default()
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

struct LiveContext {
    accounts: HashMap<String, i64>,
    current_account_id: i64,
    local_domains: HashSet<String>,
    user_time_zone: Option<String>,
    statuses_index_name: String,
    public_statuses_index_name: String,
}

impl Context for LiveContext {
    fn find_remote_account(&self, username: Option<&str>, domain: Option<&str>) -> Option<i64> {
        let username = username?;
        self.accounts.get(&account_key(username, domain)).copied()
    }

    fn current_account_id(&self) -> Option<i64> {
        Some(self.current_account_id)
    }

    fn is_local_domain(&self, domain: Option<&str>) -> bool {
        domain.is_some_and(|domain| self.local_domains.contains(&domain.to_lowercase()))
    }

    fn user_time_zone(&self) -> Option<String> {
        self.user_time_zone.clone()
    }

    fn supported_locales(&self) -> &HashSet<String> {
        static LOCALES: OnceLock<HashSet<String>> = OnceLock::new();
        LOCALES.get_or_init(|| {
            crate::app::helpers::languages_helper::supported_locales()
                .iter()
                .map(|(locale, _)| locale.clone())
                .collect()
        })
    }

    fn statuses_index_name(&self) -> &str {
        &self.statuses_index_name
    }

    fn public_statuses_index_name(&self) -> &str {
        &self.public_statuses_index_name
    }
}

fn account_key(username: &str, domain: Option<&str>) -> String {
    format!(
        "{}@{}",
        crate::vendor::ruby_string::downcase(username),
        domain
            .map(crate::vendor::ruby_string::downcase)
            .unwrap_or_default()
    )
}

fn from_terms(node: &Node, output: &mut Vec<String>) {
    match node {
        Node::Hash(pairs) => {
            let is_from = pairs.iter().any(|(key, value)| {
                *key == "prefix"
                    && value
                        .get("term")
                        .and_then(Node::text)
                        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("from"))
            });
            if is_from {
                if let Some(term) = pairs
                    .iter()
                    .find(|(key, _)| *key == "term")
                    .and_then(|(_, value)| value.text())
                {
                    output.push(term.to_owned());
                }
            }
            for (_, value) in pairs {
                from_terms(value, output);
            }
        }
        Node::Array(values) => {
            for value in values {
                from_terms(value, output);
            }
        }
        Node::Slice(_) | Node::Nil => {}
    }
}

async fn live_context(
    pool: &PgPool,
    tag_manager: &crate::app::lib::tag_manager::TagManager,
    elasticsearch: &crate::config::chewy::Elasticsearch,
    current_account_id: i64,
    tree: &Node,
) -> AppResult<LiveContext> {
    let mut terms = Vec::new();
    from_terms(tree, &mut terms);
    let mut accounts = HashMap::new();
    let mut local_domains = HashSet::new();
    for term in terms {
        if term == "me" {
            continue;
        }
        let stripped = term.strip_prefix('@').unwrap_or(&term);
        let mut parts = stripped.splitn(2, '@');
        let username = parts.next().unwrap_or_default();
        let mut domain = parts.next();
        if tag_manager.local_domain(domain) {
            if let Some(domain) = domain {
                local_domains.insert(domain.to_lowercase());
            }
            domain = None;
        }
        let account = match domain {
            Some(domain) => {
                crate::models::account::find_remote(pool, username, Some(domain)).await?
            }
            None => crate::models::account::find_local(pool, username).await?,
        };
        if let Some(account) = account {
            accounts.insert(account_key(username, domain), account.id);
        }
    }
    Ok(LiveContext {
        accounts,
        current_account_id,
        local_domains,
        user_time_zone: sqlx::query_scalar::<_, Option<String>>(
            "SELECT time_zone FROM users WHERE account_id=$1 LIMIT 1",
        )
        .bind(current_account_id)
        .fetch_optional(pool)
        .await?
        .flatten(),
        statuses_index_name: elasticsearch
            .index_name(crate::app::chewy::Index::Statuses.base_name()),
        public_statuses_index_name: elasticsearch
            .index_name(crate::app::chewy::Index::PublicStatuses.base_name()),
    })
}

fn value(json: &Json) -> serde_json::Value {
    serde_json::from_str(&json.to_json_string()).expect("transformer JSON is valid")
}

fn one_or_many(values: &[Json]) -> serde_json::Value {
    match values {
        [json] => value(json),
        values => serde_json::Value::Array(values.iter().map(value).collect()),
    }
}

pub fn request_body(request: &SearchRequest, limit: i64, offset: i64) -> serde_json::Value {
    let mut bool_query = serde_json::Map::new();
    if !request.must.is_empty() {
        bool_query.insert("must".to_owned(), one_or_many(&request.must));
    }
    if !request.must_not.is_empty() {
        bool_query.insert("must_not".to_owned(), one_or_many(&request.must_not));
    }
    let mut filters = vec![value(&request.default_filter)];
    filters.extend(request.filters.iter().map(value));
    bool_query.insert("filter".to_owned(), serde_json::Value::Array(filters));
    serde_json::json!({
        "collapse": { "field": "id" },
        "sort": [{ "id": { "order": "desc" } }],
        "size": limit,
        "from": offset,
        "query": { "bool": bool_query },
    })
}

pub async fn call(
    pool: &PgPool,
    tag_manager: &crate::app::lib::tag_manager::TagManager,
    query: Option<&str>,
    current_account_id: i64,
    options: &Options,
) -> AppResult<Vec<i64>> {
    let query = expanded_query(pool, query, options).await?;
    let Ok(tree) = crate::app::lib::search_query_parser::parse(&query) else {
        return Ok(Vec::new());
    };
    let elasticsearch = crate::config::chewy::Elasticsearch::from_process();
    let context =
        live_context(pool, tag_manager, &elasticsearch, current_account_id, &tree).await?;
    let parsed = Transformer::new(&context)
        .transform(&query, &tree)
        .map_err(|_| crate::error::AppError::InvalidDate)?;
    // `SearchQueryTransformer::QueryError` is rescued by `Api::ErrorHandling` with a 400.
    parsed
        .validate_clauses(&context)
        .map_err(|message| crate::error::AppError::InvalidParameter(message.to_owned()))?;
    let request = parsed.request(&context);
    let mut body = request_body(&request, options.limit, options.offset);
    if let Some(object) = body.as_object_mut() {
        object.insert(
            "timeout".to_owned(),
            serde_json::Value::String(
                std::env::var("ES_QUERY_TIMEOUT").unwrap_or_else(|_| "10s".to_owned()),
            ),
        );
    }
    let ids = match elasticsearch
        .search_ids(&request.indexes.join(","), &body)
        .await
    {
        Ok(ids) => ids,
        Err(_) => return Ok(Vec::new()),
    };
    let present: std::collections::HashSet<i64> =
        sqlx::query_scalar("SELECT id FROM statuses WHERE id = ANY($1)")
            .bind(&ids)
            .fetch_all(pool)
            .await?
            .into_iter()
            .collect();
    let mut results = Vec::new();
    for id in ids {
        if !present.contains(&id) {
            continue;
        }
        let facts = crate::policies::status_policy::LoadedStatusFilterFacts::load(
            pool,
            id,
            Some(current_account_id),
        )
        .await?;
        if !facts.filtered() {
            results.push(id);
        }
    }
    Ok(results)
}
