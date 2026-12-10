use std::collections::HashMap;
use std::sync::Arc;

use chrono::Utc;
use indexmap::IndexMap;
use mastodon::app::lib::inline_renderer::Renderer;
use mastodon::config::env::{Env, RailsEnv};
use mastodon::support::mastodon::cli::domains::{
    self, CrawlFetcher, CrawlFormat, CrawlOptions, CrawlResponse, PurgeOptions,
};
use mastodon::support::paperclip::storage::Backend;
use redis::aio::ConnectionManager;
use serde_json::{json, Value};
use sqlx::PgPool;

const BASE: i64 = 98_465_000_000;
const EXACT_ACCOUNT: i64 = BASE + 1;
const SUBDOMAIN_ACCOUNT: i64 = BASE + 2;
const URI_ACCOUNT: i64 = BASE + 3;
const ALLOWED_ACCOUNT: i64 = BASE + 4;
const EXACT_EMOJI: i64 = BASE + 11;
const SUBDOMAIN_EMOJI: i64 = BASE + 12;
const URI_EMOJI: i64 = BASE + 13;
const ALLOWED_EMOJI: i64 = BASE + 14;

async fn connect() -> Option<(PgPool, ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379").await
}

async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM custom_emojis WHERE id>$1 AND id<$2")
        .bind(BASE)
        .bind(BASE + 100)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id>$1 AND id<$2")
        .bind(BASE)
        .bind(BASE + 100)
        .execute(pool)
        .await;
    let _ = sqlx::query(
        "DELETE FROM domain_blocks WHERE domain LIKE '%.cli-domains.example' \
         OR domain='cli-domains.example'",
    )
    .execute(pool)
    .await;
    let _ =
        sqlx::query("DELETE FROM domain_allows WHERE domain='allowed.cli-domains-allow.example'")
            .execute(pool)
            .await;
}

#[tokio::test]
async fn domains_purge_matches_domains_uris_subdomains_blocks_and_allowlist() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    cleanup(&pool).await;
    for (id, username, domain, uri) in [
        (
            EXACT_ACCOUNT,
            "cli-domains-exact",
            "cli-domains.example",
            "https://cli-domains.example/users/exact",
        ),
        (
            SUBDOMAIN_ACCOUNT,
            "cli-domains-sub",
            "sub.cli-domains.example",
            "https://sub.cli-domains.example/users/sub",
        ),
        (
            URI_ACCOUNT,
            "cli-domains-uri",
            "handle-other.cli-domains-uri.example",
            "https://actor-target.cli-domains.example/users/uri",
        ),
        (
            ALLOWED_ACCOUNT,
            "cli-domains-allowed",
            "allowed.cli-domains-allow.example",
            "https://allowed.cli-domains-allow.example/users/allowed",
        ),
    ] {
        sqlx::query(
            "INSERT INTO accounts (id,username,domain,uri,created_at,updated_at) \
             VALUES ($1,$2,$3,NULLIF($4, ''),now(),now())",
        )
        .bind(id)
        .bind(username)
        .bind(domain)
        .bind(uri)
        .execute(&pool)
        .await
        .unwrap();
    }
    for (id, shortcode, domain, uri) in [
        (
            EXACT_EMOJI,
            "cli_domains_exact",
            "cli-domains.example",
            "https://cli-domains.example/emoji/exact",
        ),
        (
            SUBDOMAIN_EMOJI,
            "cli_domains_sub",
            "sub.cli-domains.example",
            "https://sub.cli-domains.example/emoji/sub",
        ),
        (
            URI_EMOJI,
            "cli_domains_uri",
            "handle-other.cli-domains-uri.example",
            "https://actor-target.cli-domains.example/emoji/uri",
        ),
        (
            ALLOWED_EMOJI,
            "cli_domains_allowed",
            "allowed.cli-domains-allow.example",
            "https://allowed.cli-domains-allow.example/emoji/allowed",
        ),
    ] {
        sqlx::query(
            "INSERT INTO custom_emojis (id,shortcode,domain,uri,created_at,updated_at) \
             VALUES ($1,$2,$3,$4,now(),now())",
        )
        .bind(id)
        .bind(shortcode)
        .bind(domain)
        .bind(uri)
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO domain_blocks (domain,severity,created_at,updated_at) \
         VALUES ('cli-domains.example',1,now(),now()),('sub.cli-domains.example',1,now(),now())",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO domain_allows (domain,created_at,updated_at) \
         VALUES ('allowed.cli-domains-allow.example',now(),now())",
    )
    .execute(&pool)
    .await
    .unwrap();

    let directory = tempfile::tempdir().unwrap();
    let env: Env = [(
        "PAPERCLIP_ROOT_PATH".to_owned(),
        directory.path().to_string_lossy().into_owned(),
    )]
    .into_iter()
    .collect();
    let renderer = Renderer::resolve(&env, RailsEnv::Test);
    let backend = Backend::Filesystem;
    let include = PurgeOptions {
        concurrency: 2,
        dry_run: true,
        include_subdomains: true,
        purge_domain_blocks: true,
        ..PurgeOptions::default()
    };
    let domains = vec!["CLI-DOMAINS.EXAMPLE".to_owned()];
    let dry = domains::purge(
        &pool,
        &mut redis,
        &renderer,
        &backend,
        &include,
        &domains,
        Utc::now(),
    )
    .await
    .unwrap();
    assert_eq!(
        (dry.accounts, dry.custom_emojis, dry.domain_blocks),
        (2, 2, 2)
    );

    let wildcard = domains::purge_dry_run(
        &pool,
        &PurgeOptions {
            concurrency: 2,
            dry_run: true,
            ..PurgeOptions::default()
        },
        &["*.cli-domains.example".to_owned()],
    )
    .await
    .unwrap();
    assert_eq!((wildcard.accounts, wildcard.custom_emojis), (1, 1));

    let by_uri = domains::purge(
        &pool,
        &mut redis,
        &renderer,
        &backend,
        &PurgeOptions {
            concurrency: 2,
            dry_run: true,
            by_uri: true,
            ..PurgeOptions::default()
        },
        &["actor-target.cli-domains.example".to_owned()],
        Utc::now(),
    )
    .await
    .unwrap();
    assert_eq!((by_uri.accounts, by_uri.custom_emojis), (1, 1));

    let limited = domains::purge(
        &pool,
        &mut redis,
        &renderer,
        &backend,
        &PurgeOptions {
            concurrency: 2,
            dry_run: true,
            limited_federation_mode: true,
            ..PurgeOptions::default()
        },
        &[],
        Utc::now(),
    )
    .await
    .unwrap();
    assert_eq!((limited.accounts, limited.custom_emojis), (3, 3));

    let actual = domains::purge(
        &pool,
        &mut redis,
        &renderer,
        &backend,
        &PurgeOptions {
            dry_run: false,
            ..include
        },
        &domains,
        Utc::now(),
    )
    .await
    .unwrap();
    assert!(actual.errors.is_empty());
    assert_eq!(
        (actual.accounts, actual.custom_emojis, actual.domain_blocks),
        (2, 2, 2)
    );
    let remaining_accounts: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM accounts WHERE id>$1 AND id<$2 ORDER BY id")
            .bind(BASE)
            .bind(BASE + 100)
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(remaining_accounts, [URI_ACCOUNT, ALLOWED_ACCOUNT]);
    let remaining_emojis: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM custom_emojis WHERE id>$1 AND id<$2 ORDER BY id")
            .bind(BASE)
            .bind(BASE + 100)
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(remaining_emojis, [URI_EMOJI, ALLOWED_EMOJI]);
    cleanup(&pool).await;
}

#[derive(Clone)]
struct GraphFetcher {
    responses: Arc<HashMap<String, CrawlResponse>>,
}

impl CrawlFetcher for GraphFetcher {
    fn get(&self, url: &str) -> CrawlResponse {
        self.responses
            .get(url)
            .cloned()
            .unwrap_or_else(|| Err(format!("unexpected URL: {url}")))
    }
}

fn endpoint(domain: &str, path: &str) -> String {
    format!("https://{domain}/api/v1/instance{path}")
}

#[tokio::test]
async fn domains_crawl_traverses_once_excludes_blocks_and_matches_ruby_formats() {
    let mut responses = HashMap::new();
    for (domain, users, peers, logins, registrations) in [
        (
            "alpha.example",
            json!("12 users"),
            json!(["beta.example", "sub.suspended.example"]),
            json!("5"),
            json!(3),
        ),
        (
            "beta.example",
            json!(8),
            json!(["alpha.example", "failed.example", "legacy.example"]),
            json!(4),
            json!(2),
        ),
    ] {
        responses.insert(
            endpoint(domain, ""),
            Ok((200, json!({ "stats": { "user_count": users } }))),
        );
        responses.insert(endpoint(domain, "/peers"), Ok((200, peers)));
        responses.insert(
            endpoint(domain, "/activity"),
            Ok((
                200,
                json!([{}, { "logins": logins, "registrations": registrations }, {}]),
            )),
        );
    }
    responses.insert(
        endpoint("failed.example", ""),
        Ok((200, json!({ "stats": { "user_count": 1 } }))),
    );
    responses.insert(
        endpoint("failed.example", "/peers"),
        Ok((200, json!(["child.example"]))),
    );
    responses.insert(
        endpoint("failed.example", "/activity"),
        Err("offline".to_owned()),
    );
    responses.insert(endpoint("legacy.example", ""), Ok((404, Value::Null)));
    responses.insert(endpoint("legacy.example", "/peers"), Ok((200, json!([]))));
    responses.insert(
        endpoint("legacy.example", "/activity"),
        Ok((200, json!([{}, { "logins": 1 }, {}]))),
    );
    for path in ["", "/peers", "/activity"] {
        responses.insert(endpoint("child.example", path), Ok((404, Value::Null)));
    }
    let summary = domains::crawl_with(
        vec!["alpha.example".to_owned()],
        vec!["suspended.example".to_owned()],
        &CrawlOptions {
            concurrency: 2,
            format: CrawlFormat::Summary,
            exclude_suspended: true,
        },
        Arc::new(GraphFetcher {
            responses: Arc::new(responses),
        }),
    )
    .await
    .unwrap();
    assert_eq!((summary.processed, summary.failed), (5, 1));
    assert_eq!(
        summary.stats.keys().cloned().collect::<Vec<_>>(),
        [
            "alpha.example",
            "beta.example",
            "failed.example",
            "legacy.example",
            "child.example"
        ]
    );
    assert!(!summary.stats.contains_key("sub.suspended.example"));
    assert_eq!(summary.stats["legacy.example"], None);
    assert_eq!(
        summary.stats["failed.example"]
            .as_ref()
            .and_then(|value| value.pointer("/stats/user_count"))
            .and_then(Value::as_i64),
        Some(1)
    );

    let fixture: Value = serde_json::from_str(include_str!("fixtures/cli_domains.json")).unwrap();
    assert_eq!(
        vec![
            domains::normalize_domain("Example.COM").unwrap(),
            domains::normalize_domain("*.BÜCHER.example").unwrap(),
        ],
        fixture["normalized"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    );
    assert_eq!(domains::Error::NoDomains.to_string(), fixture["no_domains"]);
    assert_eq!(
        domains::Error::DomainWithLimitedFederation.to_string(),
        fixture["limited_with_domain"]
    );
    assert_eq!(
        domains::purge_output(
            &domains::PurgeSummary::default(),
            &PurgeOptions {
                dry_run: true,
                purge_domain_blocks: true,
                ..PurgeOptions::default()
            }
        ),
        fixture["purge_dry_run"]
    );
    let mut ruby_stats = IndexMap::new();
    ruby_stats.insert(
        "alpha.example".to_owned(),
        Some(json!({
            "stats": { "user_count": "12 users" },
            "activity": [{}, { "logins": "5", "registrations": 3 }, {}]
        })),
    );
    ruby_stats.insert("failed.example".to_owned(), None);
    let ruby_summary = domains::CrawlSummary {
        stats: ruby_stats,
        processed: 2,
        failed: 1,
        elapsed_seconds: 0,
    };
    assert_eq!(
        domains::crawl_output(&ruby_summary, CrawlFormat::Summary),
        fixture["crawl_summary"]
    );
    assert_eq!(
        domains::crawl_output(&ruby_summary, CrawlFormat::Domains),
        fixture["crawl_domains"]
    );
    assert_eq!(
        domains::crawl_output(&ruby_summary, CrawlFormat::Json),
        fixture["crawl_json"]
    );
}
