use std::collections::HashMap;

use mastodon::app::lib::inline_renderer::{render_status_at, Renderer};
use serde_json::Value;
use sqlx::PgPool;

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/fan_out_payload.json"
);

fn fixture() -> Value {
    let body = std::fs::read_to_string(FIXTURE)
        .unwrap_or_else(|error| panic!("{FIXTURE}: {error} — regenerate the fixtures"));
    serde_json::from_str(&body).expect("fan_out_payload.json")
}

async fn connect() -> Option<(PgPool, redis::aio::ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://localhost:6379/9").await
}

const SEED_ORDER: [&str; 11] = [
    "accounts",
    "account_stats",
    "tags",
    "oauth_applications",
    "statuses",
    "status_stats",
    "media_attachments",
    "polls",
    "preview_cards",
    "custom_emojis",
    "quotes",
];

fn ids(rows: &Value, table: &str, column: &str) -> Vec<i64> {
    rows.get(table)
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter_map(|row| row.get(column).and_then(Value::as_i64))
                .collect()
        })
        .unwrap_or_default()
}

async fn cleanup(pool: &PgPool, rows: &Value) {
    let statuses = ids(rows, "statuses", "id");
    let accounts = ids(rows, "accounts", "id");
    let cards = ids(rows, "preview_cards", "id");
    let applications = ids(rows, "oauth_applications", "id");
    let polls = ids(rows, "polls", "id");
    let media = ids(rows, "media_attachments", "id");
    let quotes = ids(rows, "quotes", "id");
    let emojis = ids(rows, "custom_emojis", "id");
    let tags = ids(rows, "tags", "id");

    let by_status: [&str; 5] = [
        "statuses_tags",
        "preview_cards_statuses",
        "mentions",
        "status_stats",
        "statuses",
    ];
    for table in by_status {
        let column = if table == "statuses" {
            "id"
        } else {
            "status_id"
        };
        let _ = sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE {column} = ANY($1)"
        )))
        .bind(&statuses)
        .execute(pool)
        .await;
    }
    for (table, keys) in [
        ("quotes", &quotes),
        ("media_attachments", &media),
        ("polls", &polls),
        ("preview_cards", &cards),
        ("custom_emojis", &emojis),
        ("oauth_applications", &applications),
        ("tags", &tags),
    ] {
        let _ = sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE id = ANY($1)"
        )))
        .bind(keys)
        .execute(pool)
        .await;
    }
    let _ = sqlx::query("DELETE FROM statuses WHERE id = ANY($1)")
        .bind(&statuses)
        .execute(pool)
        .await;
    for table in ["account_stats", "accounts"] {
        let column = if table == "accounts" {
            "id"
        } else {
            "account_id"
        };
        let _ = sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE {column} = ANY($1)"
        )))
        .bind(&accounts)
        .execute(pool)
        .await;
    }
}

async fn insert_row(pool: &PgPool, table: &str, row: &Value) {
    let sql =
        format!("INSERT INTO {table} SELECT * FROM json_populate_record(NULL::{table}, $1::json)");
    sqlx::query(sqlx::AssertSqlSafe(&*sql))
        .bind(row)
        .execute(pool)
        .await
        .unwrap_or_else(|error| panic!("seeding {table}: {error}\n{row}"));
}

async fn seed(pool: &PgPool, rows: &Value) {
    for table in SEED_ORDER {
        let Some(list) = rows.get(table).and_then(Value::as_array) else {
            continue;
        };
        for row in list {
            let mut row = row.clone();
            if table == "statuses" {
                row["poll_id"] = Value::Null;
            }
            insert_row(pool, table, &row).await;
        }
    }

    for row in rows
        .get("statuses")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let (Some(id), Some(poll_id)) = (
            row.get("id").and_then(Value::as_i64),
            row.get("poll_id").and_then(Value::as_i64),
        ) else {
            continue;
        };
        sqlx::query("UPDATE statuses SET poll_id = $2 WHERE id = $1")
            .bind(id)
            .bind(poll_id)
            .execute(pool)
            .await
            .expect("poll_id back-fill");
    }

    for table in ["mentions", "statuses_tags", "preview_cards_statuses"] {
        for row in rows
            .get(table)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            insert_row(pool, table, row).await;
        }
    }
}

fn renderer(config: &Value) -> Renderer {
    let mut env = mastodon::config::Env::new();
    env.insert(
        "LOCAL_DOMAIN".to_owned(),
        config["local_domain"].as_str().unwrap().to_owned(),
    );
    env.insert(
        "WEB_DOMAIN".to_owned(),
        config["web_domain"].as_str().unwrap().to_owned(),
    );
    if config["use_https"].as_bool().unwrap_or(false) {
        env.insert("LOCAL_HTTPS".to_owned(), "true".to_owned());
    }
    env.insert("RAILS_ENV".to_owned(), "test".to_owned());
    Renderer::resolve(&env, mastodon::config::RailsEnv::Test)
}

#[tokio::test]
async fn the_fan_out_base_document_matches_ruby() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    let fixture = fixture();
    let rows = &fixture["rows"];

    cleanup(&pool, rows).await;
    seed(&pool, rows).await;

    for key in [
        "cache:emoji:fanoutemoji",
        "cache:emoji:fanoutremote:remote.example",
        "cache:mention:fanouta",
        "cache:mention:fanoutc",
    ] {
        let _: Result<i64, _> = redis::AsyncCommands::del(&mut redis, key).await;
    }

    let renderer = renderer(&fixture["config"]);
    let now: chrono::DateTime<chrono::Utc> = fixture["now"]
        .as_str()
        .expect("now")
        .parse()
        .expect("RFC3339 now");

    let mut failures: Vec<String> = Vec::new();
    let mut checked = 0usize;
    for payload in fixture["payloads"].as_array().expect("payloads") {
        let name = payload["name"].as_str().expect("name");
        assert!(
            payload["raise"].is_null(),
            "the generator could not render {name}: {}",
            payload["raise"]
        );
        let status_id = payload["status_id"].as_i64().expect("status_id");
        let expected = payload["json"].as_str().expect("json");

        let actual = render_status_at(&pool, &mut redis, &renderer, status_id, now)
            .await
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        let actual = mastodon::vendor::active_support_json::encode(&actual);
        if actual != expected {
            failures.push(format!("{name}\n  ruby: {expected}\n  rust: {actual}"));
        }
        checked += 1;
    }

    cleanup(&pool, rows).await;

    assert!(checked >= 16, "the corpus shrank: only {checked} payloads");
    assert!(
        failures.is_empty(),
        "{} of {checked} payloads differ:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn the_anonymous_document_carries_no_per_recipient_key() {
    let fixture = fixture();
    let absent: HashMap<String, Vec<String>> =
        serde_json::from_value(fixture["anonymous_absent_keys"].clone()).expect("absent keys");
    assert!(!absent.is_empty());
    for (name, keys) in absent {
        assert_eq!(
            keys,
            [
                "favourited",
                "reblogged",
                "muted",
                "bookmarked",
                "pinned",
                "filtered"
            ],
            "{name} leaked a per-recipient key into the shared base document"
        );
    }
}
