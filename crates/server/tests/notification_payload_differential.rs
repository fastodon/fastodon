use std::collections::HashMap;

use mastodon::app::lib::inline_renderer::{render_notification, Renderer};
use serde_json::Value;
use sqlx::PgPool;

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/notification_payload.json"
);

fn fixture() -> Value {
    let body = std::fs::read_to_string(FIXTURE)
        .unwrap_or_else(|error| panic!("{FIXTURE}: {error} — regenerate the fixtures"));
    serde_json::from_str(&body).expect("notification_payload.json")
}

async fn connect() -> Option<(PgPool, redis::aio::ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://localhost:6379/9").await
}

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

async fn insert_row(pool: &PgPool, table: &str, row: &Value) {
    let sql =
        format!("INSERT INTO {table} SELECT * FROM json_populate_record(NULL::{table}, $1::json)");
    sqlx::query(sqlx::AssertSqlSafe(&*sql))
        .bind(row)
        .execute(pool)
        .await
        .unwrap_or_else(|error| panic!("seeding {table}: {error}\n{row}"));
}

async fn cleanup(pool: &PgPool, rows: &Value) {
    let statuses = ids(rows, "statuses", "id");
    let accounts = ids(rows, "accounts", "id");
    for table in [
        "notifications",
        "favourites",
        "bookmarks",
        "status_pins",
        "mentions",
        "status_stats",
    ] {
        let column = if matches!(
            table,
            "notifications" | "status_pins" | "favourites" | "bookmarks"
        ) {
            "account_id"
        } else {
            "status_id"
        };
        let keys = if column == "account_id" {
            &accounts
        } else {
            &statuses
        };
        let _ = sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE {column} = ANY($1)"
        )))
        .bind(keys)
        .execute(pool)
        .await;
    }
    for _ in 0..2 {
        let _ = sqlx::query("DELETE FROM statuses WHERE id = ANY($1)")
            .bind(&statuses)
            .execute(pool)
            .await;
    }
    for table in ["users", "account_stats"] {
        let _ = sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE account_id = ANY($1)"
        )))
        .bind(&accounts)
        .execute(pool)
        .await;
    }
    let _ = sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind(&accounts)
        .execute(pool)
        .await;
}

async fn seed(pool: &PgPool, rows: &Value) {
    for table in [
        "accounts",
        "account_stats",
        "users",
        "statuses",
        "status_stats",
        "mentions",
        "favourites",
        "bookmarks",
        "status_pins",
        "notifications",
    ] {
        let Some(list) = rows.get(table).and_then(Value::as_array) else {
            continue;
        };
        for row in list {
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
async fn the_notification_payload_matches_ruby() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    let fixture = fixture();
    let rows = &fixture["rows"];

    cleanup(&pool, rows).await;
    seed(&pool, rows).await;

    let renderer = renderer(&fixture["config"]);
    let recipient = fixture["seed"]["recipient_id"].as_i64().expect("recipient");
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
        let notification_id = payload["notification_id"].as_i64().expect("id");
        let expected = payload["json"].as_str().expect("json");

        let actual = render_notification(
            &pool,
            &mut redis,
            &renderer,
            notification_id,
            recipient,
            None,
            now,
        )
        .await
        .unwrap_or_else(|error| panic!("{name}: {error}"));
        let actual = mastodon::vendor::active_support_json::encode(&actual);
        if actual != expected {
            failures.push(format!("{name}\n  ruby: {expected}\n  rust: {actual}"));
        }
        checked += 1;
    }

    cleanup(&pool, rows).await;

    assert!(checked >= 4, "the corpus shrank: only {checked} payloads");
    assert!(
        failures.is_empty(),
        "{} of {checked} payloads differ:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn the_nested_status_is_rendered_for_the_recipient() {
    let fixture = fixture();
    let present: HashMap<String, Vec<String>> =
        serde_json::from_value(fixture["viewer_present_keys"].clone()).expect("viewer keys");
    assert!(!present.is_empty());
    for (name, keys) in present {
        assert_eq!(
            keys,
            ["favourited", "reblogged", "muted", "bookmarked", "filtered"],
            "{name} did not render its status for the recipient"
        );
    }
}
