use mastodon::app::lib::inline_renderer::{render_announcement, render_reaction, Renderer};
use mastodon::app::lib::validation_error_formatter::ToEntry;
use mastodon::models::announcement::Announcement;
use serde_json::Value;
use sqlx::PgPool;

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/announcement_payload.json"
);

const SEED_ORDER: [&str; 12] = [
    "accounts",
    "account_stats",
    "users",
    "custom_emojis",
    "tags",
    "statuses",
    "status_stats",
    "mentions",
    "favourites",
    "announcements",
    "announcement_reactions",
    "announcement_mutes",
];

fn fixture() -> Value {
    let body = std::fs::read_to_string(FIXTURE)
        .unwrap_or_else(|error| panic!("{FIXTURE}: {error} — regenerate the fixtures"));
    serde_json::from_str(&body).expect("announcement_payload.json")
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

async fn cleanup(pool: &PgPool, redis: &mut redis::aio::ConnectionManager, rows: &Value) {
    let announcements = ids(rows, "announcements", "id");
    let accounts = ids(rows, "accounts", "id");
    let statuses = ids(rows, "statuses", "id");
    let emojis = ids(rows, "custom_emojis", "id");
    let tags = ids(rows, "tags", "id");

    for table in ["announcement_reactions", "announcement_mutes"] {
        let _ = sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE announcement_id = ANY($1) OR account_id = ANY($2)"
        )))
        .bind(&announcements)
        .bind(&accounts)
        .execute(pool)
        .await;
    }
    let _ = sqlx::query("DELETE FROM announcements WHERE id = ANY($1)")
        .bind(&announcements)
        .execute(pool)
        .await;
    for table in ["favourites", "mentions", "status_stats"] {
        let column = if table == "favourites" {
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
    let _ = sqlx::query("DELETE FROM statuses WHERE id = ANY($1)")
        .bind(&statuses)
        .execute(pool)
        .await;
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
    let _ = sqlx::query("DELETE FROM custom_emojis WHERE id = ANY($1)")
        .bind(&emojis)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM tags WHERE id = ANY($1)")
        .bind(&tags)
        .execute(pool)
        .await;

    for pattern in ["mention:annpub*", "emoji:annpub*"] {
        let _ = mastodon::config::cache::delete_matched(redis, pattern).await;
    }
}

async fn seed(pool: &PgPool, rows: &Value) {
    for table in SEED_ORDER {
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
async fn the_announcement_payload_matches_ruby() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    let fixture = fixture();
    let rows = &fixture["rows"];

    cleanup(&pool, &mut redis, rows).await;
    seed(&pool, rows).await;

    let renderer = renderer(&fixture["config"]);
    let announcement_id = fixture["seed"]["announcement_id"]
        .as_i64()
        .expect("announcement_id");
    let now: chrono::DateTime<chrono::Utc> = fixture["now"]
        .as_str()
        .expect("now")
        .parse()
        .expect("RFC3339 now");

    let record = Announcement::find(&pool, announcement_id)
        .await
        .expect("the seeded announcement");
    assert_eq!(
        record
            .statuses(&pool)
            .await
            .expect("statuses")
            .into_iter()
            .map(|status| status.id)
            .collect::<Vec<_>>(),
        fixture["seed"]["visible_status_ids"]
            .as_array()
            .expect("visible_status_ids")
            .iter()
            .map(|id| id.as_i64().expect("id"))
            .collect::<Vec<_>>(),
        "the private and discarded statuses are dropped, newest first"
    );

    let mut failures: Vec<String> = Vec::new();
    let mut checked = 0usize;

    for payload in fixture["payloads"].as_array().expect("payloads") {
        let name = payload["name"].as_str().expect("name");
        assert!(
            payload["raise"].is_null(),
            "the generator could not render {name}: {}",
            payload["raise"]
        );
        let expected = payload["json"].as_str().expect("json");
        let viewer = payload["viewer_id"].as_i64();

        let actual =
            render_announcement(&pool, &mut redis, &renderer, announcement_id, viewer, now)
                .await
                .unwrap_or_else(|error| panic!("{name}: {error}"));
        let actual = mastodon::vendor::active_support_json::encode(&actual);
        if actual != expected {
            failures.push(format!("{name}\n  ruby: {expected}\n  rust: {actual}"));
        }
        checked += 1;
    }

    for payload in fixture["reaction_payloads"].as_array().expect("reactions") {
        let name = payload["name"].as_str().expect("name");
        assert!(
            payload["raise"].is_null(),
            "the generator could not render reaction {name}: {}",
            payload["raise"]
        );
        let expected = payload["json"].as_str().expect("json");

        let reaction = record
            .reactions(&pool, None)
            .await
            .expect("reactions")
            .into_iter()
            .find(|reaction| reaction.name == name)
            .unwrap_or_else(|| panic!("no {name} group"));
        let actual = mastodon::vendor::active_support_json::encode(&render_reaction(
            &renderer, &reaction, None,
        ));
        if actual != expected {
            failures.push(format!(
                "reaction {name}\n  ruby: {expected}\n  rust: {actual}"
            ));
        }
        checked += 1;
    }

    cleanup(&pool, &mut redis, rows).await;

    assert_eq!(checked, 4, "the corpus shrank: only {checked} payloads");
    assert!(
        failures.is_empty(),
        "{} of {checked} payloads differ:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

fn parse_time(value: &Value) -> Option<chrono::NaiveDateTime> {
    value.as_str().map(|raw| {
        raw.parse::<chrono::DateTime<chrono::Utc>>()
            .expect("RFC3339")
            .naive_utc()
    })
}

fn expected_messages(value: &Value) -> Vec<String> {
    value
        .as_array()
        .expect("messages")
        .iter()
        .map(|message| message.as_str().expect("message").to_owned())
        .collect()
}

#[test]
fn the_three_models_validation_messages_match_ruby() {
    use mastodon::models::announcement::{self, Error};
    use mastodon::models::announcement_mute;
    use mastodon::models::announcement_reaction;

    let fixture = fixture();
    let now: chrono::NaiveDateTime = fixture["now"]
        .as_str()
        .expect("now")
        .parse::<chrono::DateTime<chrono::Utc>>()
        .expect("RFC3339 now")
        .naive_utc();

    let cases = fixture["validations"].as_array().expect("validations");
    assert_eq!(cases.len(), 6, "the validation corpus shrank");
    for case in cases {
        let name = case["name"].as_str().expect("name");
        let messages: Vec<String> = announcement::validate(
            case["text"].as_str().expect("text"),
            parse_time(&case["starts_at"]),
            parse_time(&case["ends_at"]),
        )
        .into_iter()
        .map(|error| Error::message(error).to_owned())
        .collect();
        assert_eq!(messages, expected_messages(&case["messages"]), "{name}");
        assert_eq!(
            announcement::set_published(None, now),
            case["published"].as_bool().expect("published"),
            "{name}: before_validation runs even when the record is invalid"
        );
    }

    let schedules = fixture["set_published"].as_array().expect("set_published");
    assert_eq!(schedules.len(), 3, "the schedule corpus shrank");
    for case in schedules {
        let name = case["name"].as_str().expect("name");
        let published = announcement::set_published(parse_time(&case["scheduled_at"]), now);
        assert_eq!(
            published,
            case["published"].as_bool().expect("published"),
            "{name}"
        );
        assert_eq!(
            published,
            case["published_at_set"]
                .as_bool()
                .expect("published_at_set"),
            "{name}: published_at is stamped exactly when published is set"
        );
    }

    let dependents = &fixture["dependent_messages"];
    assert_eq!(
        announcement_mute::validate(true)
            .into_iter()
            .map(|error| announcement_mute::Error::message(error).to_owned())
            .collect::<Vec<_>>(),
        expected_messages(&dependents["mute_taken"])
    );

    let reaction_messages = |name: &str, custom_emoji: bool, new_reaction: bool, others: i64| {
        announcement_reaction::validate(name, custom_emoji, new_reaction, others)
            .into_iter()
            .map(|error| announcement_reaction::Error::message(error).to_owned())
            .collect::<Vec<_>>()
    };

    assert_eq!(
        reaction_messages("", false, true, 2),
        expected_messages(&dependents["reaction_blank"])
    );
    assert_eq!(
        reaction_messages("annpubfar", false, true, 2),
        expected_messages(&dependents["reaction_unrecognized"]),
        "a remote-only shortcode resolves to no local emoji"
    );
    assert_eq!(
        reaction_messages("😉", false, true, mastodon::validators::reaction::LIMIT),
        expected_messages(&dependents["reaction_limit"])
    );
}
