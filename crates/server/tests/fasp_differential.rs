use mastodon::app::lib::validation_error_formatter::ToEntry;
use mastodon::models::fasp::{self, backfill_request, subscription};
use serde_json::Value;
use sqlx::PgPool;

const PROVIDER: i64 = 9_697_000_001;
const ACCOUNT_BASE: i64 = 9_697_100_000;
const STATUS_BASE: i64 = 9_697_200_000;
const USER_BASE: i64 = 9_697_300_000;

fn document() -> Value {
    serde_json::from_str(include_str!("fixtures/fasp.json")).expect("valid JSON")
}

async fn cleanup(pool: &PgPool) {
    for statement in [
        "DELETE FROM statuses WHERE id > 9697200000 AND id < 9697300000",
        "DELETE FROM users WHERE id > 9697300000 AND id < 9697400000",
        "DELETE FROM account_stats WHERE account_id > 9697100000 AND account_id < 9697200000",
        "DELETE FROM accounts WHERE id > 9697100000 AND id < 9697200000",
        "DELETE FROM fasp_providers WHERE id = 9697000001",
    ] {
        let _ = sqlx::query(statement).execute(pool).await;
    }
}

async fn seed(pool: &PgPool) {
    sqlx::query(
        "INSERT INTO fasp_providers \
         (id,name,base_url,remote_identifier,provider_public_key_pem,server_private_key_pem,\
          created_at,updated_at) \
         VALUES ($1,'p','https://fasp.example','rid','pem','pem',now(),now())",
    )
    .bind(PROVIDER)
    .execute(pool)
    .await
    .unwrap();

    for (index, (username, domain, discoverable, silenced)) in [
        ("fasp-local-ok", None, true, false),
        ("fasp-local-unapproved", None, true, false),
        ("fasp-local-unconfirmed", None, true, false),
        ("fasp-remote-ok", Some("remote.example"), true, false),
        ("fasp-remote-silenced", Some("remote.example"), true, true),
        ("fasp-remote-hidden", Some("remote.example"), false, false),
    ]
    .iter()
    .enumerate()
    {
        let id = ACCOUNT_BASE + index as i64 + 1;
        sqlx::query(
            "INSERT INTO accounts (id,username,domain,discoverable,silenced_at,indexable,\
             created_at,updated_at) VALUES ($1,$2,$3,$4,$5,TRUE,now(),now())",
        )
        .bind(id)
        .bind(username)
        .bind(*domain)
        .bind(discoverable)
        .bind(silenced.then(|| chrono::Utc::now().naive_utc()))
        .execute(pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO account_stats (account_id,statuses_count,following_count,\
             followers_count,created_at,updated_at) VALUES ($1,0,0,0,now(),now())",
        )
        .bind(id)
        .execute(pool)
        .await
        .unwrap();
    }

    for (index, (account_offset, approved, confirmed)) in
        [(1_i64, true, true), (2, false, true), (3, true, false)]
            .iter()
            .enumerate()
    {
        sqlx::query(
            "INSERT INTO users (id,account_id,email,approved,confirmed_at,created_at,updated_at) \
             VALUES ($1,$2,$3,$4,$5,now(),now())",
        )
        .bind(USER_BASE + index as i64 + 1)
        .bind(ACCOUNT_BASE + account_offset)
        .bind(format!("fasp{index}@example.com"))
        .bind(approved)
        .bind(confirmed.then(|| chrono::Utc::now().naive_utc()))
        .execute(pool)
        .await
        .unwrap();
    }

    for (index, (account_offset, visibility, deleted)) in [
        (1_i64, 0, false),
        (1, 1, false),
        (1, 0, true),
        (4, 0, false),
    ]
    .iter()
    .enumerate()
    {
        sqlx::query(
            "INSERT INTO statuses (id,account_id,text,visibility,deleted_at,created_at,updated_at) \
             VALUES ($1,$2,'',$3,$4,now(),now())",
        )
        .bind(STATUS_BASE + index as i64 + 1)
        .bind(ACCOUNT_BASE + account_offset)
        .bind(*visibility)
        .bind(deleted.then(|| chrono::Utc::now().naive_utc()))
        .execute(pool)
        .await
        .unwrap();
    }
}

fn ids(row: &Value) -> Vec<i64> {
    row["ids"]
        .as_array()
        .expect("ids")
        .iter()
        .map(|id| id.as_i64().expect("id"))
        .collect()
}

fn messages(row: &Value) -> Vec<String> {
    row["messages"]
        .as_array()
        .expect("messages")
        .iter()
        .map(|message| message.as_str().expect("message").to_owned())
        .collect()
}

#[test]
fn the_constants_and_pure_helpers_match_ruby() {
    let document = document();

    assert_eq!(
        fasp::DATA_CATEGORIES.to_vec(),
        document["data_categories"]
            .as_array()
            .expect("categories")
            .iter()
            .map(|value| value.as_str().expect("category"))
            .collect::<Vec<_>>()
    );
    assert_eq!(
        subscription::TYPES.to_vec(),
        document["subscription_types"]
            .as_array()
            .expect("types")
            .iter()
            .map(|value| value.as_str().expect("type"))
            .collect::<Vec<_>>()
    );
    assert_eq!(
        fasp::follow_recommendation::max_age().num_seconds(),
        document["follow_recommendation_max_age"]
            .as_i64()
            .expect("max age")
    );

    for row in document["threshold"].as_array().expect("threshold") {
        let threshold = subscription::Threshold::from_json(&row["input"]);
        assert_eq!(
            i64::from(threshold.timeframe.expect("timeframe")),
            row["timeframe"].as_i64().expect("timeframe"),
            "threshold {:?}",
            row["input"]
        );
        assert_eq!(
            i64::from(threshold.shares.expect("shares")),
            row["shares"].as_i64().unwrap()
        );
        assert_eq!(
            i64::from(threshold.likes.expect("likes")),
            row["likes"].as_i64().unwrap()
        );
        assert_eq!(
            i64::from(threshold.replies.expect("replies")),
            row["replies"].as_i64().unwrap()
        );
    }

    for row in document["backfill_validation"]
        .as_array()
        .expect("backfill validation")
    {
        let got: Vec<String> = backfill_request::validate(
            row["category"].as_str(),
            row["max_count"].as_i64().map(|count| count as i32),
        )
        .iter()
        .map(|error| error.message().to_owned())
        .collect();
        assert_eq!(got, messages(row), "backfill {:?}", row["category"]);
    }

    for row in document["subscription_validation"]
        .as_array()
        .expect("subscription validation")
    {
        let got: Vec<String> =
            subscription::validate(row["category"].as_str(), row["subscription_type"].as_str())
                .iter()
                .map(|error| error.message().to_owned())
                .collect();
        assert_eq!(
            got,
            messages(row),
            "subscription {:?} {:?}",
            row["category"],
            row["subscription_type"]
        );
    }
}

#[tokio::test]
async fn the_backfill_scope_selects_what_rails_selects() {
    let Some(pool) = crate::support::db::pg().await else {
        eprintln!("skipping: PostgreSQL unavailable");
        return;
    };
    cleanup(&pool).await;
    seed(&pool).await;

    let document = document();
    for row in document["backfill_scope"].as_array().expect("scope") {
        let request = backfill_request::BackfillRequest {
            id: 0,
            category: row["category"].as_str().expect("category").to_owned(),
            created_at: chrono::Utc::now().naive_utc(),
            cursor: row["cursor"].as_str().map(str::to_owned),
            fasp_provider_id: PROVIDER,
            fulfilled: false,
            max_count: row["max_count"].as_i64().expect("max_count") as i32,
            updated_at: chrono::Utc::now().naive_utc(),
        };
        let got: Vec<i64> = request
            .next_ids(&pool)
            .await
            .expect("scope runs")
            .into_iter()
            .filter(|id| *id > 9_697_000_000 && *id < 9_698_000_000)
            .collect();
        assert_eq!(
            got,
            ids(row),
            "backfill scope {:?} max {:?} cursor {:?}",
            row["category"],
            row["max_count"],
            row["cursor"]
        );
    }

    for category in ["account", "content"] {
        let limited = backfill_request::BackfillRequest {
            id: 0,
            category: category.to_owned(),
            created_at: chrono::Utc::now().naive_utc(),
            cursor: None,
            fasp_provider_id: PROVIDER,
            fulfilled: false,
            max_count: 1,
            updated_at: chrono::Utc::now().naive_utc(),
        };
        assert_eq!(
            limited.next_ids(&pool).await.expect("scope runs").len(),
            1,
            "max_count caps the {category} scope"
        );
    }

    cleanup(&pool).await;
}
