use std::time::Duration;

use chrono::{DateTime, FixedOffset, NaiveDate};
use mastodon::app::controllers::admin::dashboard_controller;
use mastodon::app::lib::admin::metrics::dimension::{self, Dimension};
use mastodon::app::lib::admin::metrics::measure::{Key, Measure};
use mastodon::app::lib::admin::metrics::retention::Retention;
use mastodon::app::lib::admin::metrics::{ParamValue, Params, Window};
use mastodon::config::Env;
use mastodon::models::admin_server_check as server_check;
use mastodon::models::user_role::{Privilege, UserRole};
use mastodon::policies::Actor;
use redis::aio::ConnectionManager;
use serde_json::{json, Value};
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;

const LOCAL: i64 = 102023508787200002;
const REMOTE: i64 = 102023508787200000;
const SUBDOMAIN: i64 = 102029171097600000;
const OTHER: i64 = 102023508787200001;
const EARLIER: i64 = 102006521856000001;
const ACCOUNTS: [i64; 5] = [LOCAL, REMOTE, SUBDOMAIN, OTHER, EARLIER];

const TAG: i64 = 9_681_000_010;
const DOMAIN: &str = "metrics.example";
const SUBDOMAIN_HOST: &str = "sub.metrics.example";

fn at(value: &str) -> DateTime<FixedOffset> {
    DateTime::parse_from_rfc3339(value).expect("an rfc3339 instant")
}

fn window() -> Window {
    Window::new(at("2019-05-01T00:00:00Z"), at("2019-05-04T00:00:00Z"))
}

fn status_id(value: &str) -> i64 {
    mastodon::support::snowflake::id_at_seconds(at(value).timestamp())
}

async fn connect() -> Option<(PgPool, ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379/5").await
}

async fn dashboard_pool() -> Option<PgPool> {
    let url = std::env::var("TEST_DATABASE_URL")
        .unwrap_or_else(|_| "postgresql://localhost/mastodon_test".to_owned());
    PgPoolOptions::new()
        .acquire_timeout(Duration::from_secs(2))
        .max_connections(1)
        .connect(&url)
        .await
        .ok()
}

async fn cleanup(pool: &PgPool, redis: &mut ConnectionManager) {
    for statement in [
        "DELETE FROM statuses_tags WHERE tag_id=$1",
        "DELETE FROM tags WHERE id=$1",
    ] {
        let _ = sqlx::query(statement).bind(TAG).execute(pool).await;
    }
    for statement in [
        "DELETE FROM media_attachments WHERE account_id=ANY($1)",
        "DELETE FROM reports WHERE account_id=ANY($1) OR target_account_id=ANY($1)",
        "DELETE FROM follows WHERE account_id=ANY($1) OR target_account_id=ANY($1)",
        "DELETE FROM statuses WHERE account_id=ANY($1)",
        "DELETE FROM users WHERE account_id=ANY($1)",
        "DELETE FROM accounts WHERE id=ANY($1)",
    ] {
        let _ = sqlx::query(statement)
            .bind(ACCOUNTS.as_slice())
            .execute(pool)
            .await;
    }
    let _ = sqlx::query("REFRESH MATERIALIZED VIEW instances")
        .execute(pool)
        .await;
    let keys: Vec<String> = redis::cmd("KEYS")
        .arg("*adminmetrics*")
        .query_async(redis)
        .await
        .unwrap_or_default();
    for key in keys {
        let _: i64 = redis::cmd("DEL")
            .arg(key)
            .query_async(redis)
            .await
            .unwrap_or_default();
    }
}

async fn seed(pool: &PgPool) {
    for (id, username, domain, created_at) in [
        (LOCAL, "metrics-local", None, "2019-04-29T10:00:00Z"),
        (
            REMOTE,
            "metrics-remote",
            Some(DOMAIN),
            "2019-05-02T10:00:00Z",
        ),
        (
            SUBDOMAIN,
            "metrics-sub",
            Some(SUBDOMAIN_HOST),
            "2019-05-03T10:00:00Z",
        ),
        (
            OTHER,
            "metrics-other",
            Some("other.example"),
            "2019-05-02T10:00:00Z",
        ),
        (EARLIER, "metrics-earlier", None, "2019-04-29T10:00:00Z"),
    ] {
        sqlx::query(
            "INSERT INTO accounts (id,username,domain,created_at,updated_at) \
             VALUES ($1,$2,$3,$4,$4)",
        )
        .bind(id)
        .bind(username)
        .bind(domain)
        .bind(at(created_at).naive_utc())
        .execute(pool)
        .await
        .unwrap();
    }

    for (account, created_at, sign_in, locale) in [
        (LOCAL, "2019-05-02T12:00:00Z", "2019-05-03T09:00:00Z", "fr"),
        (
            EARLIER,
            "2019-04-29T12:00:00Z",
            "2019-05-02T09:00:00Z",
            "de",
        ),
    ] {
        sqlx::query(
            "INSERT INTO users (account_id,email,encrypted_password,locale,current_sign_in_at,created_at,updated_at) \
             VALUES ($1,$2,'',$3,$4,$5,$5)",
        )
        .bind(account)
        .bind(format!("metrics-{account}@example.com"))
        .bind(locale)
        .bind(at(sign_in).naive_utc())
        .bind(at(created_at).naive_utc())
        .execute(pool)
        .await
        .unwrap();
    }

    sqlx::query("INSERT INTO tags (id,name,created_at,updated_at) VALUES ($1,$2,now(),now())")
        .bind(TAG)
        .bind(format!("adminmetrics{TAG}"))
        .execute(pool)
        .await
        .unwrap();

    for (account, instant, language) in [
        (REMOTE, "2019-05-02T10:00:00Z", Some("fr")),
        (SUBDOMAIN, "2019-05-03T11:00:00Z", None),
        (LOCAL, "2019-05-02T12:00:00Z", Some("en")),
        (OTHER, "2019-04-29T12:00:00Z", Some("de")),
    ] {
        let id = status_id(instant);
        sqlx::query(
            "INSERT INTO statuses (id,account_id,text,language,created_at,updated_at) \
             VALUES ($1,$2,'',$3,$4,$4)",
        )
        .bind(id)
        .bind(account)
        .bind(language)
        .bind(at(instant).naive_utc())
        .execute(pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO statuses_tags (status_id,tag_id) VALUES ($1,$2)")
            .bind(id)
            .bind(TAG)
            .execute(pool)
            .await
            .unwrap();
    }

    for (account, target, created_at) in [
        (LOCAL, REMOTE, "2019-05-02T13:00:00Z"),
        (REMOTE, LOCAL, "2019-05-03T13:00:00Z"),
    ] {
        sqlx::query(
            "INSERT INTO follows (account_id,target_account_id,created_at,updated_at) \
             VALUES ($1,$2,$3,$3)",
        )
        .bind(account)
        .bind(target)
        .bind(at(created_at).naive_utc())
        .execute(pool)
        .await
        .unwrap();
    }

    for (target, created_at, action_taken_at) in [
        (REMOTE, "2019-05-02T14:00:00Z", None),
        (LOCAL, "2019-04-29T14:00:00Z", Some("2019-05-03T14:00:00Z")),
    ] {
        sqlx::query(
            "INSERT INTO reports (account_id,target_account_id,action_taken_at,created_at,updated_at) \
             VALUES ($1,$2,$3,$4,$4)",
        )
        .bind(LOCAL)
        .bind(target)
        .bind(action_taken_at.map(|value| at(value).naive_utc()))
        .bind(at(created_at).naive_utc())
        .execute(pool)
        .await
        .unwrap();
    }

    sqlx::query(
        // The measure buckets media by its snowflake id, so the id carries the creation time.
        "INSERT INTO media_attachments \
         (id,account_id,file_file_size,thumbnail_file_size,created_at,updated_at) \
         VALUES (((date_part('epoch', $2::timestamp) * 1000)::bigint << 16) + 1,$1,1000,24,$2,$2)",
    )
    .bind(REMOTE)
    .bind(at("2019-05-02T10:00:00Z").naive_utc())
    .execute(pool)
    .await
    .unwrap();

    sqlx::query("REFRESH MATERIALIZED VIEW instances")
        .execute(pool)
        .await
        .unwrap();
}

fn measure(key: Key, params: Params) -> Measure {
    Measure {
        key,
        window: Some(window()),
        params,
    }
}

fn instance_params(include_subdomains: bool) -> Params {
    let params = Params::new().with_text("domain", DOMAIN);
    if include_subdomains {
        params.with("include_subdomains", ParamValue::Bool(true))
    } else {
        params
    }
}

fn tag_params() -> Params {
    Params::new().with_text("id", TAG.to_string())
}

fn series(values: &[(&str, &str)]) -> Value {
    Value::Array(
        values
            .iter()
            .map(|(date, value)| json!({ "date": date, "value": value }))
            .collect(),
    )
}

fn row_for<'a>(data: &'a Value, key: &str) -> &'a Value {
    data.as_array()
        .expect("an array of rows")
        .iter()
        .find(|row| row["key"] == json!(key))
        .unwrap_or_else(|| panic!("no row keyed {key} in {data}"))
}

fn dimension(key: dimension::Key, limit: Option<i64>, params: Params) -> Dimension {
    Dimension {
        key,
        window: window(),
        limit,
        params,
    }
}

fn config() -> dimension::Config {
    dimension::Config {
        local_domain: "local.example".to_owned(),
        mastodon_version: "4.7.0".to_owned(),
        vips_binary: "vips".into(),
        ffprobe_binary: "ffprobe".into(),
        runtime_description: "rustc 1.0.0".to_owned(),
        runtime_version: "1.0.0".to_owned(),
        elasticsearch: dimension::Elasticsearch::default(),
    }
}

#[tokio::test]
async fn dashboard_loader_matches_the_upstream_scopes_and_policy() {
    let Some(pool) = dashboard_pool().await else {
        return;
    };
    for statement in [
        "CREATE TEMP TABLE appeals (approved_at timestamp, rejected_at timestamp)",
        "CREATE TEMP TABLE reports (action_taken_at timestamp)",
        "CREATE TEMP TABLE tags (id bigint, reviewed_at timestamp, requested_review_at timestamp)",
        "CREATE TEMP TABLE tag_trends (tag_id bigint)",
        "CREATE TEMP TABLE users (approved boolean)",
        "INSERT INTO appeals VALUES (NULL,NULL),(now(),NULL),(NULL,NULL)",
        "INSERT INTO reports VALUES (NULL),(now()),(NULL)",
        "INSERT INTO tags VALUES (1,NULL,now()),(2,NULL,now()),(3,now(),now())",
        "INSERT INTO tag_trends VALUES (1),(3)",
        "INSERT INTO users VALUES (FALSE),(TRUE),(FALSE)",
    ] {
        sqlx::query(statement).execute(&pool).await.unwrap();
    }

    let role = UserRole {
        id: Some(1),
        permissions: Privilege::ViewDashboard.bit(),
        position: 1,
        ..UserRole::default()
    };
    let actor = Actor {
        role: &role,
        everyone_permissions: 0,
        current_account_id: Some(1),
        current_user_id: Some(1),
    };
    let config = server_check::Config::resolve(
        &Env::from([
            ("RAILS_ENV".to_owned(), "test".to_owned()),
            ("LOCAL_DOMAIN".to_owned(), "example.test".to_owned()),
        ]),
        mastodon::app::lib::request::Environment::resolve(
            &Env::from([
                ("RAILS_ENV".to_owned(), "test".to_owned()),
                ("LOCAL_DOMAIN".to_owned(), "example.test".to_owned()),
            ]),
            mastodon::config::RailsEnv::Test,
        )
        .unwrap(),
    );
    let now = DateTime::parse_from_rfc3339("2026-08-03T17:45:00Z")
        .unwrap()
        .with_timezone(&chrono::Utc);
    let paperclip_options: mastodon::support::paperclip::attachment::Options =
        mastodon::config::paperclip::resolve(
            mastodon::config::env::process(),
            mastodon::config::RailsEnv::Test,
            "/srv/mastodon",
        );
    let store = mastodon::support::paperclip::storage::Backend::Filesystem;
    let storage = mastodon::models::concerns::attachmentable::Storage {
        options: &paperclip_options,
        store: &store,
    };
    let binaries =
        mastodon::models::media_attachment::Binaries::resolve(mastodon::config::env::process());
    let context = server_check::Context {
        pool: &pool,
        storage: Ok(storage),
        binaries: &binaries,
        config: &config,
    };
    let dashboard = dashboard_controller::index(&context, &actor, now)
        .await
        .unwrap();
    assert_eq!(
        dashboard.pending,
        dashboard_controller::PendingCounts {
            appeals: 2,
            reports: 2,
            tags: 1,
            users: 2,
        }
    );
    // A user who may only view the dashboard sees no server check.
    assert_eq!(dashboard.pending_server_checks, 0);
    assert_eq!(
        dashboard.time_period,
        dashboard_controller::TimePeriod {
            start_at: NaiveDate::from_ymd_opt(2026, 7, 5).unwrap(),
            end_at: NaiveDate::from_ymd_opt(2026, 8, 3).unwrap(),
        }
    );

    let forbidden_role = UserRole::nobody();
    let forbidden = Actor {
        role: &forbidden_role,
        everyone_permissions: 0,
        current_account_id: Some(1),
        current_user_id: Some(1),
    };
    assert!(matches!(
        dashboard_controller::index(&context, &forbidden, now).await,
        Err(mastodon::error::AppError::Forbidden(_))
    ));
    pool.close().await;
}

#[tokio::test]
async fn the_metrics_match_their_upstream_queries() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    cleanup(&pool, &mut redis).await;
    seed(&pool).await;

    let cases: Vec<(Measure, i64, Option<i64>, Value)> = vec![
        (
            measure(Key::NewUsers, Params::new()),
            1,
            Some(1),
            series(&[
                ("2019-05-01", "0"),
                ("2019-05-02", "1"),
                ("2019-05-03", "0"),
                ("2019-05-04", "0"),
            ]),
        ),
        (
            measure(Key::OpenedReports, Params::new()),
            1,
            Some(1),
            series(&[
                ("2019-05-01", "0"),
                ("2019-05-02", "1"),
                ("2019-05-03", "0"),
                ("2019-05-04", "0"),
            ]),
        ),
        (
            measure(Key::ResolvedReports, Params::new()),
            1,
            Some(0),
            series(&[
                ("2019-05-01", "0"),
                ("2019-05-02", "0"),
                ("2019-05-03", "1"),
                ("2019-05-04", "0"),
            ]),
        ),
        (
            measure(Key::InstanceAccounts, instance_params(false)),
            1,
            None,
            series(&[
                ("2019-05-01", "0"),
                ("2019-05-02", "1"),
                ("2019-05-03", "0"),
                ("2019-05-04", "0"),
            ]),
        ),
        (
            measure(Key::InstanceAccounts, instance_params(true)),
            2,
            None,
            series(&[
                ("2019-05-01", "0"),
                ("2019-05-02", "1"),
                ("2019-05-03", "1"),
                ("2019-05-04", "0"),
            ]),
        ),
        (
            measure(Key::InstanceStatuses, instance_params(false)),
            1,
            None,
            series(&[
                ("2019-05-01", "0"),
                ("2019-05-02", "1"),
                ("2019-05-03", "0"),
                ("2019-05-04", "0"),
            ]),
        ),
        (
            measure(Key::InstanceStatuses, instance_params(true)),
            2,
            None,
            series(&[
                ("2019-05-01", "0"),
                ("2019-05-02", "1"),
                ("2019-05-03", "1"),
                ("2019-05-04", "0"),
            ]),
        ),
        (
            measure(Key::InstanceFollows, instance_params(false)),
            1,
            None,
            series(&[
                ("2019-05-01", "0"),
                ("2019-05-02", "1"),
                ("2019-05-03", "0"),
                ("2019-05-04", "0"),
            ]),
        ),
        (
            measure(Key::InstanceFollowers, instance_params(false)),
            1,
            None,
            series(&[
                ("2019-05-01", "0"),
                ("2019-05-02", "0"),
                ("2019-05-03", "1"),
                ("2019-05-04", "0"),
            ]),
        ),
        (
            measure(Key::InstanceReports, instance_params(false)),
            1,
            None,
            series(&[
                ("2019-05-01", "0"),
                ("2019-05-02", "1"),
                ("2019-05-03", "0"),
                ("2019-05-04", "0"),
            ]),
        ),
        (
            measure(Key::InstanceMediaAttachments, instance_params(false)),
            1024,
            None,
            series(&[
                ("2019-05-01", "0"),
                ("2019-05-02", "1024"),
                ("2019-05-03", "0"),
                ("2019-05-04", "0"),
            ]),
        ),
        (
            measure(Key::TagServers, tag_params()),
            2,
            Some(1),
            series(&[
                ("2019-05-01", "0"),
                ("2019-05-02", "2"),
                ("2019-05-03", "1"),
                ("2019-05-04", "0"),
            ]),
        ),
    ];

    for (measure, total, previous_total, data) in cases {
        let label = format!("{:?} {}", measure.key, measure.params.canonicalized());
        assert_eq!(
            measure
                .perform_total_query(&pool, &mut redis)
                .await
                .unwrap_or_else(|error| panic!("{label}: {error}")),
            total,
            "{label} total"
        );
        assert_eq!(
            measure
                .perform_previous_total_query(&pool, &mut redis)
                .await
                .unwrap_or_else(|error| panic!("{label}: {error}")),
            previous_total,
            "{label} previous total"
        );
        assert_eq!(
            measure
                .perform_data_query(&pool, &mut redis)
                .await
                .unwrap_or_else(|error| panic!("{label}: {error}")),
            data,
            "{label} data"
        );
    }

    let config = config();

    let languages = dimension(dimension::Key::Languages, Some(20), Params::new())
        .perform_query(&pool, &mut redis, &config, "en")
        .await
        .unwrap();
    assert_eq!(row_for(&languages, "fr")["value"], json!("1"));
    assert_eq!(row_for(&languages, "fr")["human_key"], json!("French"));
    assert_eq!(row_for(&languages, "de")["value"], json!("1"));

    let servers = dimension(dimension::Key::Servers, Some(50), Params::new())
        .perform_query(&pool, &mut redis, &config, "en")
        .await
        .unwrap();
    assert_eq!(row_for(&servers, DOMAIN)["value"], json!("1"));
    assert_eq!(row_for(&servers, SUBDOMAIN_HOST)["value"], json!("1"));
    assert_eq!(row_for(&servers, "local.example")["value"], json!("1"));
    assert_eq!(
        row_for(&servers, "local.example")["human_key"],
        json!("local.example")
    );

    let tag_servers = dimension(dimension::Key::TagServers, Some(50), tag_params())
        .perform_query(&pool, &mut redis, &config, "en")
        .await
        .unwrap();
    assert_eq!(row_for(&tag_servers, DOMAIN)["value"], json!("1"));
    assert_eq!(row_for(&tag_servers, SUBDOMAIN_HOST)["value"], json!("1"));
    assert_eq!(row_for(&tag_servers, "local.example")["value"], json!("1"));

    let tag_languages = dimension(dimension::Key::TagLanguages, Some(50), tag_params())
        .perform_query(&pool, &mut redis, &config, "en")
        .await
        .unwrap();
    assert_eq!(row_for(&tag_languages, "fr")["value"], json!("1"));
    assert_eq!(row_for(&tag_languages, "en")["value"], json!("1"));
    assert_eq!(row_for(&tag_languages, "und")["value"], json!("1"));
    assert_eq!(row_for(&tag_languages, "und")["human_key"], json!("und"));

    let instance_languages = dimension(
        dimension::Key::InstanceLanguages,
        Some(50),
        Params::new().with_text("domain", DOMAIN),
    )
    .perform_query(&pool, &mut redis, &config, "en")
    .await
    .unwrap();
    assert_eq!(
        instance_languages,
        json!([{ "key": "fr", "human_key": "French", "value": "1" }])
    );

    let instance_accounts = dimension(
        dimension::Key::InstanceAccounts,
        Some(50),
        Params::new().with_text("domain", DOMAIN),
    )
    .perform_query(&pool, &mut redis, &config, "en")
    .await
    .unwrap();
    assert_eq!(
        instance_accounts,
        json!([{ "key": "metrics-remote", "human_key": "metrics-remote", "value": "1" }])
    );

    let sources = dimension(dimension::Key::Sources, Some(50), Params::new())
        .perform_query(&pool, &mut redis, &config, "en")
        .await
        .unwrap();
    assert_eq!(row_for(&sources, "web")["value"], json!("1"));
    assert_eq!(row_for(&sources, "web")["human_key"], json!("Website"));

    let space = dimension(dimension::Key::SpaceUsage, None, Params::new())
        .perform_query(&pool, &mut redis, &config, "en")
        .await
        .unwrap();
    for key in ["postgresql", "redis", "media"] {
        let row = row_for(&space, key);
        assert_eq!(row["unit"], json!("bytes"));
        assert!(row["value"].as_str().unwrap().parse::<i64>().is_ok());
        assert!(!row["human_value"].as_str().unwrap().is_empty());
    }
    assert_eq!(
        row_for(&space, "media")["human_key"],
        json!("Media storage")
    );

    let versions = dimension(dimension::Key::SoftwareVersions, None, Params::new())
        .perform_query(&pool, &mut redis, &config, "en")
        .await
        .unwrap();
    assert_eq!(row_for(&versions, "mastodon")["value"], json!("4.7.0"));
    assert_eq!(row_for(&versions, "rust")["human_value"], json!("1.0.0"));
    assert!(row_for(&versions, "postgresql")["value"]
        .as_str()
        .unwrap()
        .starts_with(|c: char| c.is_ascii_digit()));
    assert!(!row_for(&versions, "redis")["value"]
        .as_str()
        .unwrap()
        .is_empty());

    let retention = Retention::new(
        NaiveDate::from_ymd_opt(2019, 5, 1).unwrap(),
        NaiveDate::from_ymd_opt(2019, 5, 4).unwrap(),
        Some("day"),
    );
    let cohorts = retention.perform_query(&pool).await.unwrap();
    assert_eq!(cohorts.len(), 4);
    assert_eq!(
        cohorts.iter().map(|c| c.data.len()).collect::<Vec<_>>(),
        vec![4, 3, 2, 1]
    );
    assert_eq!(
        cohorts[0].period,
        DateTime::parse_from_rfc3339("2019-05-01T00:00:00Z").unwrap()
    );
    assert!(cohorts[0].data.iter().all(|datum| datum.value == "0"));

    let joined = &cohorts[1];
    assert_eq!(joined.frequency, "day");
    assert_eq!(
        joined
            .data
            .iter()
            .map(|datum| (datum.value.clone(), datum.rate))
            .collect::<Vec<_>>(),
        vec![
            ("1".to_owned(), 1.0),
            ("1".to_owned(), 1.0),
            ("0".to_owned(), 0.0),
        ]
    );

    cleanup(&pool, &mut redis).await;
}
