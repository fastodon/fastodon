use std::collections::{HashSet, VecDeque};
use std::sync::Arc;
use std::time::Instant;

use chrono::{DateTime, Utc};
use futures_util::stream::{FuturesUnordered, StreamExt};
use indexmap::IndexMap;
use redis::aio::ConnectionManager;
use serde_json::Value;
use sqlx::PgPool;

use crate::app::lib::inline_renderer::Renderer;
use crate::app::services::delete_account_service;
use crate::models::concerns::attachmentable::Storage;
use crate::models::custom_emoji::{CustomEmojiRow, COLUMNS as EMOJI_COLUMNS};
use crate::support::paperclip::storage::Backend;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PurgeOptions {
    pub concurrency: i64,
    pub verbose: bool,
    pub dry_run: bool,
    pub limited_federation_mode: bool,
    pub by_uri: bool,
    pub include_subdomains: bool,
    pub purge_domain_blocks: bool,
}

impl Default for PurgeOptions {
    fn default() -> Self {
        Self {
            concurrency: 5,
            verbose: false,
            dry_run: false,
            limited_federation_mode: false,
            by_uri: false,
            include_subdomains: false,
            purge_domain_blocks: false,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PurgeSummary {
    pub accounts: usize,
    pub domain_blocks: usize,
    pub custom_emojis: usize,
    pub errors: Vec<(i64, String)>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, clap::ValueEnum)]
pub enum CrawlFormat {
    #[default]
    Summary,
    Domains,
    Json,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CrawlOptions {
    pub concurrency: i64,
    pub format: CrawlFormat,
    pub exclude_suspended: bool,
}

impl Default for CrawlOptions {
    fn default() -> Self {
        Self {
            concurrency: 50,
            format: CrawlFormat::Summary,
            exclude_suspended: false,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct CrawlSummary {
    pub stats: IndexMap<String, Option<Value>>,
    pub processed: usize,
    pub failed: usize,
    pub elapsed_seconds: u64,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Cannot run with this concurrency setting, must be at least 1")]
    InvalidConcurrency,
    #[error("DOMAIN parameter not supported with --limited-federation-mode")]
    DomainWithLimitedFederation,
    #[error("No domain(s) given")]
    NoDomains,
    #[error("invalid domain: {0}")]
    InvalidDomain(String),
    #[error("invalid crawl format: {0}")]
    InvalidFormat(String),
    #[error(transparent)]
    Application(#[from] crate::error::AppError),
    #[error(transparent)]
    Database(#[from] sqlx::Error),
}

pub fn normalize_domain(domain: &str) -> Result<String, Error> {
    let domain = domain.trim();
    let (wildcard, host) = domain
        .strip_prefix("*.")
        .map_or((false, domain), |host| (true, host));
    let normalized = crate::vendor::addressable_host::normalize_domain(Some(host))
        .map_err(|_| Error::InvalidDomain(domain.to_owned()))?
        .filter(|value| !value.is_empty())
        .ok_or_else(|| Error::InvalidDomain(domain.to_owned()))?;
    Ok(if wildcard {
        format!("*.{normalized}")
    } else {
        normalized
    })
}

pub fn validate_purge(options: &PurgeOptions, domains: &[String]) -> Result<(), Error> {
    if options.concurrency < 1 {
        return Err(Error::InvalidConcurrency);
    }
    if options.limited_federation_mode && !domains.is_empty() {
        return Err(Error::DomainWithLimitedFederation);
    }
    if !options.limited_federation_mode && domains.is_empty() {
        return Err(Error::NoDomains);
    }
    Ok(())
}

struct Targets {
    domains: Vec<String>,
    subdomains: Vec<String>,
    uri_patterns: Vec<String>,
}

fn targets(domains: &[String], include_subdomains: bool) -> Result<Targets, Error> {
    let normalized = domains
        .iter()
        .map(|domain| normalize_domain(domain))
        .collect::<Result<Vec<_>, _>>()?;
    let mut exact = Vec::new();
    let mut subdomains = Vec::new();
    for domain in normalized {
        if let Some(domain) = domain.strip_prefix("*.") {
            subdomains.push(format!(
                "%.{}",
                crate::models::application_record::sanitize_sql_like(domain)
            ));
        } else {
            exact.push(domain);
        }
    }
    if include_subdomains {
        subdomains.extend(exact.iter().map(|domain| {
            format!(
                "%.{}",
                crate::models::application_record::sanitize_sql_like(domain)
            )
        }));
    }
    let uri_patterns = exact
        .iter()
        .map(|domain| crate::models::application_record::sanitize_sql_like(domain))
        .chain(subdomains.iter().cloned())
        .map(|pattern| format!("https://{pattern}/%"))
        .collect();
    Ok(Targets {
        domains: exact,
        subdomains,
        uri_patterns,
    })
}

async fn account_ids(
    pool: &PgPool,
    options: &PurgeOptions,
    targets: &Targets,
) -> Result<Vec<i64>, sqlx::Error> {
    if options.limited_federation_mode {
        return sqlx::query_scalar(
            "SELECT id FROM accounts WHERE domain IS NOT NULL \
             AND domain NOT IN (SELECT domain FROM domain_allows) ORDER BY id",
        )
        .fetch_all(pool)
        .await;
    }
    let predicate = if options.by_uri {
        "uri ILIKE ANY($1)"
    } else {
        "domain = ANY($2) OR domain ILIKE ANY($3)"
    };
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT id FROM accounts WHERE domain IS NOT NULL AND ({predicate}) ORDER BY id"
    )))
    .bind(&targets.uri_patterns)
    .bind(&targets.domains)
    .bind(&targets.subdomains)
    .fetch_all(pool)
    .await
}

async fn emojis(
    pool: &PgPool,
    options: &PurgeOptions,
    targets: &Targets,
) -> Result<Vec<CustomEmojiRow>, sqlx::Error> {
    if options.limited_federation_mode {
        return sqlx::query_as::<_, CustomEmojiRow>(sqlx::AssertSqlSafe(format!(
            "SELECT {EMOJI_COLUMNS} FROM custom_emojis WHERE domain IS NOT NULL \
             AND domain NOT IN (SELECT domain FROM domain_allows) ORDER BY id"
        )))
        .fetch_all(pool)
        .await;
    }
    let predicate = if options.by_uri {
        "uri ILIKE ANY($1)"
    } else {
        "domain = ANY($2) OR domain ILIKE ANY($3)"
    };
    sqlx::query_as::<_, CustomEmojiRow>(sqlx::AssertSqlSafe(format!(
        "SELECT {EMOJI_COLUMNS} FROM custom_emojis WHERE domain IS NOT NULL AND ({predicate}) ORDER BY id"
    )))
    .bind(&targets.uri_patterns)
    .bind(&targets.domains)
    .bind(&targets.subdomains)
    .fetch_all(pool)
    .await
}

async fn domain_block_ids(
    pool: &PgPool,
    options: &PurgeOptions,
    targets: &Targets,
) -> Result<Vec<i64>, sqlx::Error> {
    if !options.purge_domain_blocks || options.limited_federation_mode {
        return Ok(Vec::new());
    }
    sqlx::query_scalar(
        "SELECT id FROM domain_blocks WHERE domain = ANY($1) \
         OR domain ILIKE ANY($2) ORDER BY id",
    )
    .bind(&targets.domains)
    .bind(&targets.subdomains)
    .fetch_all(pool)
    .await
}

struct PurgePlan {
    account_ids: Vec<i64>,
    emojis: Vec<CustomEmojiRow>,
    domain_block_ids: Vec<i64>,
}

impl PurgePlan {
    fn summary(&self) -> PurgeSummary {
        PurgeSummary {
            accounts: self.account_ids.len(),
            domain_blocks: self.domain_block_ids.len(),
            custom_emojis: self.emojis.len(),
            errors: Vec::new(),
        }
    }
}

async fn purge_plan(
    pool: &PgPool,
    options: &PurgeOptions,
    domains: &[String],
) -> Result<PurgePlan, Error> {
    validate_purge(options, domains)?;
    let targets = targets(domains, options.include_subdomains)?;
    Ok(PurgePlan {
        account_ids: account_ids(pool, options, &targets).await?,
        emojis: emojis(pool, options, &targets).await?,
        domain_block_ids: domain_block_ids(pool, options, &targets).await?,
    })
}

pub async fn purge_dry_run(
    pool: &PgPool,
    options: &PurgeOptions,
    domains: &[String],
) -> Result<PurgeSummary, Error> {
    Ok(purge_plan(pool, options, domains).await?.summary())
}

pub async fn purge(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    backend: &Backend,
    options: &PurgeOptions,
    domains: &[String],
    now: DateTime<Utc>,
) -> Result<PurgeSummary, Error> {
    let plan = purge_plan(pool, options, domains).await?;
    let mut summary = plan.summary();
    if options.dry_run {
        return Ok(summary);
    }

    let concurrency =
        usize::try_from(options.concurrency).map_err(|_| Error::InvalidConcurrency)?;
    let results = futures_util::stream::iter(plan.account_ids.into_iter().map(|id| {
        let pool = pool.clone();
        let mut redis = redis.clone();
        let renderer = renderer.clone();
        let backend = backend.clone();
        let verbose = options.verbose;
        async move {
            let result = async {
                if verbose {
                    eprintln!("Processing {id}");
                }
                let mut account = crate::models::account::find(&pool, id).await?;
                let mut context = delete_account_service::Context {
                    pool: &pool,
                    redis: &mut redis,
                    ap_ctx: &renderer.ctx,
                    now,
                };
                let storage = Storage {
                    options: &renderer.paperclip,
                    store: &backend,
                };
                delete_account_service::call(
                    &mut context,
                    &storage,
                    &mut account,
                    &delete_account_service::Options {
                        reserve_username: false,
                        skip_side_effects: true,
                        ..delete_account_service::Options::default()
                    },
                )
                .await
            }
            .await;
            (id, result)
        }
    }))
    .buffer_unordered(concurrency)
    .collect::<Vec<_>>()
    .await;
    for (id, result) in results {
        if let Err(error) = result {
            summary.errors.push((id, error.to_string()));
        }
    }

    if !plan.domain_block_ids.is_empty() {
        sqlx::query("DELETE FROM domain_blocks WHERE id = ANY($1)")
            .bind(&plan.domain_block_ids)
            .execute(pool)
            .await?;
    }
    let emoji_backend = backend.clone();
    let emoji_storage = Storage {
        options: &renderer.paperclip,
        store: &emoji_backend,
    };
    for emoji in plan.emojis {
        emoji
            .destroy(pool, redis, &emoji_storage)
            .await
            .map_err(|error| crate::error::AppError::Internal(format!("{error:?}")))?;
    }
    crate::models::instance::Instance::refresh(pool).await?;
    Ok(summary)
}

pub fn purge_output(summary: &PurgeSummary, options: &PurgeOptions) -> String {
    let suffix = if options.dry_run { " (DRY RUN)" } else { "" };
    let mut lines = vec![format!("Removed {} accounts{suffix}", summary.accounts)];
    if options.purge_domain_blocks {
        lines.push(format!(
            "Removed {} domain blocks{suffix}",
            summary.domain_blocks
        ));
    }
    lines.push(format!(
        "Removed {} custom emojis{suffix}",
        summary.custom_emojis
    ));
    format!("{}\n", lines.join("\n"))
}

pub type CrawlResponse = Result<(u16, Value), String>;

pub trait CrawlFetcher: Send + Sync {
    fn get(&self, url: &str) -> CrawlResponse;
}

#[derive(Clone)]
pub struct HttpFetcher {
    pub environment: crate::app::lib::request::Environment,
}

impl CrawlFetcher for HttpFetcher {
    fn get(&self, url: &str) -> CrawlResponse {
        let date = crate::app::services::activitypub_context::http_date(Utc::now());
        let mut request = crate::app::lib::request::PreparedRequest::new(
            "get",
            url,
            &date,
            None,
            &self.environment,
        )
        .map_err(|error| format!("{error:?}"))?;
        request.add_headers("Accept", "application/json");
        let mut response = request
            .perform(None)
            .map_err(|error| format!("{error:?}"))?;
        let code = response.code;
        if code != 200 {
            return Ok((code, Value::Null));
        }
        let body = response
            .body_with_limit(crate::app::lib::request::DEFAULT_BODY_LIMIT)
            .map_err(|error| format!("{error:?}"))?;
        let value = serde_json::from_slice(&body).map_err(|error| error.to_string())?;
        Ok((code, value))
    }
}

struct Visit {
    domain: String,
    stats: Option<Value>,
    peers: Vec<String>,
    failed: bool,
}

fn visit(fetcher: &dyn CrawlFetcher, domain: String) -> Visit {
    let mut stats = None;
    let mut peers = Vec::new();
    let instance_url = format!("https://{domain}/api/v1/instance");
    let Ok((code, value)) = fetcher.get(&instance_url) else {
        return Visit {
            domain,
            stats,
            peers,
            failed: true,
        };
    };
    if code == 200 {
        stats = Some(value);
    }

    let peers_url = format!("https://{domain}/api/v1/instance/peers");
    let Ok((code, value)) = fetcher.get(&peers_url) else {
        return Visit {
            domain,
            stats,
            peers,
            failed: true,
        };
    };
    if code == 200 {
        let Some(values) = value.as_array() else {
            return Visit {
                domain,
                stats,
                peers,
                failed: true,
            };
        };
        peers = values
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
    }

    let activity_url = format!("https://{domain}/api/v1/instance/activity");
    let Ok((code, activity)) = fetcher.get(&activity_url) else {
        return Visit {
            domain,
            stats,
            peers,
            failed: true,
        };
    };
    if code == 200 {
        if let Some(Value::Object(object)) = stats.as_mut() {
            object.insert("activity".to_owned(), activity);
        }
    }
    Visit {
        domain,
        stats,
        peers,
        failed: false,
    }
}

fn suspended(domain: &str, blocked: &[String]) -> bool {
    blocked
        .iter()
        .any(|blocked| domain == blocked || domain.ends_with(&format!(".{blocked}")))
}

pub async fn crawl_with(
    seeds: Vec<String>,
    blocked: Vec<String>,
    options: &CrawlOptions,
    fetcher: Arc<dyn CrawlFetcher>,
) -> Result<CrawlSummary, Error> {
    if options.concurrency < 1 {
        return Err(Error::InvalidConcurrency);
    }
    let concurrency =
        usize::try_from(options.concurrency).map_err(|_| Error::InvalidConcurrency)?;
    let started = Instant::now();
    let mut queue = VecDeque::from(seeds);
    let mut seen = HashSet::new();
    let mut active = FuturesUnordered::new();
    let mut summary = CrawlSummary::default();
    loop {
        while active.len() < concurrency {
            let Some(domain) = queue.pop_front() else {
                break;
            };
            if !seen.insert(domain.clone())
                || options.exclude_suspended && suspended(&domain, &blocked)
            {
                continue;
            }
            summary.stats.insert(domain.clone(), None);
            let fetcher = Arc::clone(&fetcher);
            active.push(tokio::task::spawn_blocking(move || {
                visit(fetcher.as_ref(), domain)
            }));
        }
        let Some(result) = active.next().await else {
            break;
        };
        match result {
            Ok(result) => {
                summary.processed += 1;
                summary.failed += usize::from(result.failed);
                summary.stats.insert(result.domain, result.stats);
                for peer in result.peers {
                    if !seen.contains(&peer) {
                        queue.push_back(peer);
                    }
                }
            }
            Err(_) => {
                summary.processed += 1;
                summary.failed += 1;
            }
        }
    }
    summary.elapsed_seconds = started.elapsed().as_secs_f64().round() as u64;
    Ok(summary)
}

pub async fn crawl(
    pool: &PgPool,
    start: Option<String>,
    options: &CrawlOptions,
    fetcher: Arc<dyn CrawlFetcher>,
) -> Result<CrawlSummary, Error> {
    let seeds = match start {
        Some(domain) => vec![domain],
        None => {
            sqlx::query_scalar("SELECT domain FROM instances")
                .fetch_all(pool)
                .await?
        }
    };
    let blocked = sqlx::query_scalar("SELECT domain FROM domain_blocks WHERE severity = 1")
        .fetch_all(pool)
        .await?;
    crawl_with(seeds, blocked, options, fetcher).await
}

pub fn crawl_output(summary: &CrawlSummary, format: CrawlFormat) -> String {
    match format {
        CrawlFormat::Summary => {
            let stats = summary.stats.values().filter_map(Option::as_ref);
            let total_domains = stats.clone().count();
            let total_users = stats
                .clone()
                .map(|value| ruby_to_i(value.pointer("/stats/user_count")))
                .sum::<i64>();
            let total_active = stats
                .clone()
                .map(|value| activity_number(value, "logins"))
                .sum::<i64>();
            let total_joined = stats
                .map(|value| activity_number(value, "registrations"))
                .sum::<i64>();
            format!(
                "Visited {} domains, {} failed ({}s elapsed)\nTotal servers: {total_domains}\nTotal registered: {total_users}\nTotal active last week: {total_active}\nTotal joined last week: {total_joined}\n",
                summary.processed, summary.failed, summary.elapsed_seconds
            )
        }
        CrawlFormat::Domains => format!(
            "{}\n",
            summary.stats.keys().cloned().collect::<Vec<_>>().join("\n")
        ),
        CrawlFormat::Json => {
            let compact = summary
                .stats
                .iter()
                .filter_map(|(domain, value)| value.clone().map(|value| (domain.clone(), value)))
                .collect::<IndexMap<_, _>>();
            format!(
                "{}\n",
                serde_json::to_string(&compact).unwrap_or_else(|_| "{}".to_owned())
            )
        }
    }
}

fn activity_number(value: &Value, field: &str) -> i64 {
    let Some(activity) = value.get("activity").and_then(Value::as_array) else {
        return 0;
    };
    if activity.len() <= 2 {
        return 0;
    }
    ruby_to_i(activity[1].get(field))
}

fn ruby_to_i(value: Option<&Value>) -> i64 {
    match value {
        Some(Value::Number(number)) => number
            .as_i64()
            .or_else(|| number.as_u64().and_then(|value| i64::try_from(value).ok()))
            .unwrap_or(0),
        Some(Value::String(value)) => {
            let value = value.trim_start();
            let sign = value
                .strip_prefix(['-', '+'])
                .map(|rest| (&value[..1], rest))
                .unwrap_or(("", value));
            let digits = sign
                .1
                .chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>();
            format!("{}{digits}", sign.0).parse().unwrap_or(0)
        }
        _ => 0,
    }
}
