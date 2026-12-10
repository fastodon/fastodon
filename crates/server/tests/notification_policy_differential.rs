use mastodon::models::notification_policy::{
    compat_filter_value, NotificationPolicy, Policy, PolicyChanges, MAX_MEANINGFUL_COUNT,
};
use serde_json::Value;
use sqlx::PgPool;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

fn rows(name: &str) -> Vec<Vec<String>> {
    crate::support::corpus::tsv(&format!("{FIXTURES}{name}"))
        .into_iter()
        .skip(1)
        .collect()
}

#[test]
fn max_meaningful_count_matches_the_fixture() {
    let rows = rows("notification_policy_constants.tsv");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0][0], "MAX_MEANINGFUL_COUNT");
    let expected: i64 = rows[0][1].parse().expect("integer value");
    assert_eq!(MAX_MEANINGFUL_COUNT, expected);
    assert_eq!(MAX_MEANINGFUL_COUNT, 100);
}

#[test]
fn all_six_for_attributes_share_the_identical_policy_mapping() {
    let rows = rows("notification_policy_enums.tsv");

    let attrs = [
        "for_not_following",
        "for_not_followers",
        "for_new_accounts",
        "for_private_mentions",
        "for_limited_accounts",
        "for_bots",
    ];

    for attr in attrs {
        let attr_rows: Vec<_> = rows.iter().filter(|row| row[0] == attr).collect();
        assert_eq!(
            attr_rows.len(),
            3,
            "{attr} should have exactly 3 mapping rows"
        );

        for row in attr_rows {
            let name = &row[1];
            let value: i32 = row[2].parse().expect("integer value");

            let by_name = Policy::from_name(name)
                .unwrap_or_else(|| panic!("{attr}: unrecognised name {name:?}"));
            assert_eq!(
                by_name.value(),
                value,
                "{attr}: {name} should map to {value}"
            );

            let by_value = Policy::from_value(value)
                .unwrap_or_else(|| panic!("{attr}: unrecognised value {value}"));
            assert_eq!(
                by_value.name(),
                name,
                "{attr}: {value} should map to {name}"
            );
        }
    }
}

#[test]
fn policy_matches_the_ruby_enum_declaration_order_and_values() {
    assert_eq!(Policy::Accept.name(), "accept");
    assert_eq!(Policy::Accept.value(), 0);
    assert_eq!(Policy::Filter.name(), "filter");
    assert_eq!(Policy::Filter.value(), 1);
    assert_eq!(Policy::Drop.name(), "drop");
    assert_eq!(Policy::Drop.value(), 2);
}

#[test]
fn schema_defaults_match_the_fixture_and_are_not_uniform() {
    let rows = rows("notification_policy_defaults.tsv");
    assert_eq!(rows.len(), 6);

    let mut defaults = std::collections::HashMap::new();
    for row in &rows {
        let attr = row[0].clone();
        let default = Policy::from_name(&row[1])
            .unwrap_or_else(|| panic!("{attr}: unrecognised default name {:?}", row[1]));
        defaults.insert(attr, default);
    }

    assert_eq!(defaults["for_not_following"], Policy::Accept);
    assert_eq!(defaults["for_not_followers"], Policy::Accept);
    assert_eq!(defaults["for_new_accounts"], Policy::Accept);
    assert_eq!(defaults["for_private_mentions"], Policy::Filter);
    assert_eq!(defaults["for_limited_accounts"], Policy::Filter);
    assert_eq!(defaults["for_bots"], Policy::Accept);
}

#[test]
fn compat_setter_existence_matches_the_fixture() {
    let rows = rows("notification_policy_compat_setter_existence.tsv");
    assert_eq!(rows.len(), 6);

    let mut defined = std::collections::HashMap::new();
    for row in &rows {
        let attr = row[0].clone();
        let is_defined: bool = row[2].parse().expect("boolean value");
        defined.insert(attr, is_defined);
    }

    assert!(defined["for_not_following"]);
    assert!(defined["for_not_followers"]);
    assert!(defined["for_new_accounts"]);
    assert!(defined["for_private_mentions"]);
    assert!(!defined["for_limited_accounts"]);
    assert!(defined["for_bots"]);
}

#[test]
fn compat_setter_values_match_ruby_truthiness_not_boolean_truthiness() {
    let rows = rows("notification_policy_compat_setter_values.tsv");
    assert_eq!(rows.len(), 30);

    for row in &rows {
        let attr = &row[0];
        let probe = row[1].as_str();
        let result = Policy::from_name(&row[2])
            .unwrap_or_else(|| panic!("{attr}/{probe}: unrecognised result {:?}", row[2]));

        let flag = match probe {
            "true" => true,
            "false" | "nil" => false,
            "zero_int" | "empty_string" | "string_false" => true,
            other => panic!("unknown probe {other:?}"),
        };

        assert_eq!(
            compat_filter_value(flag),
            result,
            "{attr}/{probe}: expected {result:?}"
        );
    }
}

#[test]
fn compat_filter_value_unit() {
    assert_eq!(compat_filter_value(true), Policy::Filter);
    assert_eq!(compat_filter_value(false), Policy::Accept);
}

fn summarize_fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/notification_policy_summarize.json"))
        .expect("valid JSON")
}

async fn seed_summarize_fixture(pool: &PgPool, fixture: &Value) {
    let account_ids: Vec<i64> = fixture["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_i64().unwrap())
        .collect();
    let request_ids: Vec<i64> = fixture["notification_requests"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_i64().unwrap())
        .collect();

    sqlx::query("DELETE FROM notification_requests WHERE id = ANY($1)")
        .bind(&request_ids)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind(&account_ids)
        .execute(pool)
        .await
        .unwrap();

    for row in fixture["accounts"].as_array().unwrap() {
        let suspended_at = row["suspended_at"].as_str().map(|time| {
            chrono::DateTime::parse_from_rfc3339(time)
                .unwrap()
                .naive_utc()
        });
        sqlx::query(
            "INSERT INTO accounts (id, username, suspended_at, created_at, updated_at) \
             VALUES ($1, $2, $3, NOW(), NOW())",
        )
        .bind(row["id"].as_i64().unwrap())
        .bind(row["username"].as_str().unwrap())
        .bind(suspended_at)
        .execute(pool)
        .await
        .unwrap();
    }

    for row in fixture["notification_requests"].as_array().unwrap() {
        sqlx::query(
            "INSERT INTO notification_requests \
                (id, account_id, from_account_id, notifications_count, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, NOW(), NOW())",
        )
        .bind(row["id"].as_i64().unwrap())
        .bind(row["account_id"].as_i64().unwrap())
        .bind(row["from_account_id"].as_i64().unwrap())
        .bind(row["notifications_count"].as_i64().unwrap())
        .execute(pool)
        .await
        .unwrap();
    }
}

#[tokio::test]
async fn summarize_matches_active_record_and_caps_where_upstream_pick_does_not() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    let fixture = summarize_fixture();
    seed_summarize_fixture(&pool, &fixture).await;

    let max_meaningful_count = fixture["max_meaningful_count"].as_i64().unwrap();
    assert_eq!(max_meaningful_count, MAX_MEANINGFUL_COUNT);

    for case in fixture["expected"].as_array().unwrap() {
        let owner_id = case["owner_account_id"].as_i64().unwrap();
        if owner_id == fixture["capped_owner"].as_i64().unwrap() {
            continue;
        }
        let expected_requests = case["pending_requests_count"].as_i64().unwrap();
        let expected_notifications = case["pending_notifications_count"].as_i64().unwrap();

        let counts = NotificationPolicy::summarize(&pool, owner_id)
            .await
            .unwrap();
        assert_eq!(
            counts.pending_requests_count, expected_requests,
            "owner {owner_id}"
        );
        assert_eq!(
            counts.pending_notifications_count, expected_notifications,
            "owner {owner_id}"
        );
    }

    let capped_owner = fixture["capped_owner"].as_i64().unwrap();
    let expected = fixture["expected"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["owner_account_id"].as_i64().unwrap() == capped_owner)
        .expect("capped_owner case present");
    let upstream_requests = expected["pending_requests_count"].as_i64().unwrap();
    let upstream_notifications = expected["pending_notifications_count"].as_i64().unwrap();
    assert_eq!(upstream_requests, 105, "upstream measured as uncapped");
    assert_eq!(
        upstream_notifications, 5565,
        "upstream measured as uncapped"
    );

    let (still_uncapped_count, still_uncapped_sum): (i64, i64) = sqlx::query_as(
        "SELECT count(*), coalesce(sum(notifications_count), 0)::bigint \
         FROM notification_requests \
         INNER JOIN accounts ON accounts.id = notification_requests.from_account_id \
         WHERE notification_requests.account_id = $1 AND accounts.suspended_at IS NULL \
         LIMIT 100",
    )
    .bind(capped_owner)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        still_uncapped_count, 105,
        "upstream's dead LIMIT, reproduced live"
    );
    assert_eq!(
        still_uncapped_sum, 5565,
        "upstream's dead LIMIT, reproduced live"
    );

    let counts = NotificationPolicy::summarize(&pool, capped_owner)
        .await
        .unwrap();
    assert_eq!(counts.pending_requests_count, MAX_MEANINGFUL_COUNT);
    assert_eq!(counts.pending_notifications_count, 5_050);
}

#[tokio::test]
async fn find_or_initialize_and_update_round_trip() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };

    const ACCOUNT_ID: i64 = 9_712_001;
    sqlx::query("DELETE FROM notification_policies WHERE account_id = $1")
        .bind(ACCOUNT_ID)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM accounts WHERE id = $1")
        .bind(ACCOUNT_ID)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO accounts (id, username, created_at, updated_at) VALUES ($1, $2, NOW(), NOW())",
    )
    .bind(ACCOUNT_ID)
    .bind("polreq_round_trip")
    .execute(&pool)
    .await
    .unwrap();

    let fresh = NotificationPolicy::find_or_initialize_for_account(&pool, ACCOUNT_ID)
        .await
        .unwrap();
    assert!(fresh.persisted.is_none());
    assert_eq!(fresh.for_bots, Policy::Accept);
    assert_eq!(fresh.for_private_mentions, Policy::Filter);
    assert_eq!(fresh.for_limited_accounts, Policy::Filter);

    let inserted = fresh.update(&pool, PolicyChanges::default()).await.unwrap();
    assert!(inserted.persisted.is_some());
    assert_eq!(inserted.for_bots, Policy::Accept);

    let reloaded = NotificationPolicy::find_or_initialize_for_account(&pool, ACCOUNT_ID)
        .await
        .unwrap();
    assert_eq!(reloaded.persisted, inserted.persisted);

    let before = inserted.persisted.unwrap().updated_at;
    let same_value = inserted
        .update(
            &pool,
            PolicyChanges {
                for_bots: Some(Policy::Accept),
                ..PolicyChanges::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(same_value.persisted.unwrap().updated_at, before);

    let compat_updated = same_value
        .update_v1_compat(&pool, None, None, None, None, Some(true))
        .await
        .unwrap();
    assert_eq!(compat_updated.for_bots, Policy::Filter);
    assert!(compat_updated.persisted.unwrap().updated_at >= before);

    sqlx::query("DELETE FROM notification_policies WHERE account_id = $1")
        .bind(ACCOUNT_ID)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM accounts WHERE id = $1")
        .bind(ACCOUNT_ID)
        .execute(&pool)
        .await
        .unwrap();
}
