use std::collections::HashSet;
use std::time::Duration;

use mastodon::models::report::{
    self, action_taken, create_validation_errors, media_attachments_count, unresolved, Category,
    NewReport, Report, OBJECT_TYPE,
};
use serde_json::Value;
use sqlx::postgres::PgPoolOptions;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

fn rows(name: &str) -> Vec<Vec<String>> {
    crate::support::corpus::tsv(&format!("{FIXTURES}{name}"))
        .into_iter()
        .skip(1)
        .collect()
}

#[test]
fn category_matches_report_categories_measured_from_rails() {
    let corpus = rows("report_categories.tsv");
    assert_eq!(
        corpus.len(),
        4,
        "Report.categories should have exactly 4 entries"
    );

    for row in &corpus {
        let name = row[0].as_str();
        let value: i64 = row[1].parse().expect("integer value column");

        let category = Category::from_name(name)
            .unwrap_or_else(|| panic!("Category::from_name has no entry for {name:?}"));
        assert_eq!(category.name(), name);
        assert_eq!(category.value(), value, "value mismatch for {name:?}");
        assert_eq!(Category::from_value(value), Some(category));
    }
}

#[test]
fn category_values_are_non_contiguous_as_measured() {
    assert_eq!(Category::Other.value(), 0);
    assert_eq!(Category::Spam.value(), 1_000);
    assert_eq!(Category::Legal.value(), 1_500);
    assert_eq!(Category::Violation.value(), 2_000);
}

#[test]
fn category_rejects_unknown_names_and_values() {
    assert_eq!(Category::from_name(""), None);
    assert_eq!(Category::from_name("Spam"), None);
    assert_eq!(Category::from_value(1), None);
    assert_eq!(Category::from_value(1_001), None);
    assert_eq!(Category::from_value(-1), None);
}

#[test]
fn object_type_is_the_constant_flag() {
    assert_eq!(OBJECT_TYPE, "flag");
    assert_eq!(report::OBJECT_TYPE, "flag");
}

#[test]
fn action_taken_is_true_iff_action_taken_at_is_present() {
    assert!(!action_taken(None::<i64>));
    assert!(action_taken(Some(0)));
    assert!(action_taken(Some(1_753_142_400)));
    assert!(action_taken(Some(-1)));
}

#[test]
fn unresolved_is_the_negation_of_action_taken() {
    assert!(unresolved(None::<i64>));
    assert!(!unresolved(Some(1_753_142_400)));

    for action_taken_at in [None, Some(0), Some(1_753_142_400), Some(-1)] {
        assert_eq!(unresolved(action_taken_at), !action_taken(action_taken_at));
    }
}

#[test]
fn media_attachments_count_is_zero_for_no_statuses() {
    assert_eq!(media_attachments_count(&[], 0), 0);
    assert_eq!(media_attachments_count(&[], 7), 7);
}

#[test]
fn media_attachments_count_sums_ordered_ids_when_all_present() {
    let statuses = [
        (1_i64, Some(vec![10_i64, 11, 12])),
        (2, Some(vec![])),
        (3, Some(vec![13])),
    ];
    assert_eq!(media_attachments_count(&statuses, 0), 4);
    assert_eq!(media_attachments_count(&statuses, 100), 104);
}

#[test]
fn media_attachments_count_equals_the_fallback_when_all_nil() {
    let statuses = [(1_i64, None), (2, None), (3, None)];
    assert_eq!(media_attachments_count(&statuses, 9), 9);
    assert_eq!(media_attachments_count(&statuses, 0), 0);
}

#[test]
fn media_attachments_count_mixes_direct_sums_with_a_single_fallback_addition() {
    let statuses = [
        (1_i64, Some(vec![10_i64, 11])),
        (2, None),
        (3, Some(vec![12])),
        (4, None),
        (5, Some(vec![])),
    ];
    assert_eq!(media_attachments_count(&statuses, 5), 3 + 5);
}

#[test]
fn media_attachments_count_adds_the_fallback_exactly_once() {
    for nil_count in [1, 2, 5] {
        let statuses: Vec<(i64, Option<Vec<i64>>)> = (0..nil_count).map(|id| (id, None)).collect();
        assert_eq!(media_attachments_count(&statuses, 3), 3);
    }
}

#[test]
fn media_attachments_count_ignores_the_status_id_itself() {
    let a = [(999_i64, Some(vec![1_i64, 2, 3]))];
    let b = [(1_i64, Some(vec![1_i64, 2, 3]))];
    assert_eq!(
        media_attachments_count(&a, 0),
        media_attachments_count(&b, 0)
    );
}

fn report_fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/report_fixture.json")).expect("valid JSON")
}

fn existing_rule_ids(fixture: &Value) -> HashSet<i64> {
    fixture["seed"]["rules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_i64().unwrap())
        .collect()
}

fn matching_rules_count(existing: &HashSet<i64>, rule_ids: Option<&[i64]>) -> i64 {
    match rule_ids {
        None => 0,
        Some(ids) => ids
            .iter()
            .collect::<HashSet<_>>()
            .intersection(&existing.iter().collect())
            .count() as i64,
    }
}

#[test]
fn rule_ids_validation_matches_the_real_model() {
    let fixture = report_fixture();
    let existing = existing_rule_ids(&fixture);
    let cases = fixture["rule_cases"].as_array().unwrap();
    assert_eq!(cases.len(), 12);

    for case in cases {
        let label = case["label"].as_str().unwrap();
        let category = Category::from_name(case["category"].as_str().unwrap()).unwrap();
        let rule_ids: Option<Vec<i64>> = case["rule_ids"]
            .as_array()
            .map(|ids| ids.iter().map(|id| id.as_i64().unwrap()).collect());
        let expected_valid = case["valid"].as_bool().unwrap();
        let expected_errors: Vec<&str> = case["errors"]
            .as_array()
            .unwrap()
            .iter()
            .map(|error| error.as_str().unwrap())
            .collect();

        let matching = matching_rules_count(&existing, rule_ids.as_deref());
        let errors = create_validation_errors(category, "", true, rule_ids.as_deref(), matching);
        let messages: Vec<String> = errors.iter().map(|e| e.full_message("en")).collect();

        assert_eq!(errors.is_empty(), expected_valid, "[{label}] valid?");
        assert_eq!(messages, expected_errors, "[{label}] errors");
    }
}

#[test]
fn comment_length_validation_matches_the_real_model() {
    let fixture = report_fixture();
    let cases = fixture["comment_cases"].as_array().unwrap();
    assert_eq!(cases.len(), 4);

    for case in cases {
        let label = case["label"].as_str().unwrap();
        let is_local = case["is_local"].as_bool().unwrap();
        let comment_length = case["comment_length"].as_u64().unwrap() as usize;
        let comment = "a".repeat(comment_length);
        let expected_valid = case["valid"].as_bool().unwrap();
        let expected_errors: Vec<&str> = case["errors"]
            .as_array()
            .unwrap()
            .iter()
            .map(|error| error.as_str().unwrap())
            .collect();

        let errors = create_validation_errors(Category::Spam, &comment, is_local, None, 0);
        let messages: Vec<String> = errors.iter().map(|e| e.full_message("en")).collect();
        assert_eq!(errors.is_empty(), expected_valid, "[{label}] valid?");
        assert_eq!(messages, expected_errors, "[{label}] errors");
    }
}

#[tokio::test]
async fn database_backed_report_methods_match_active_record() {
    let database_url = std::env::var("TEST_DATABASE_URL")
        .unwrap_or_else(|_| "postgresql://localhost/mastodon_test".to_owned());
    let pool = match PgPoolOptions::new()
        .acquire_timeout(Duration::from_secs(2))
        .connect(&database_url)
        .await
    {
        Ok(pool) => pool,
        Err(_) => {
            eprintln!("skipping: PostgreSQL unavailable");
            return;
        }
    };

    let redis_url =
        std::env::var("TEST_REDIS_URL").unwrap_or_else(|_| "redis://localhost:6379".to_owned());
    let Ok(client) = redis::Client::open(redis_url) else {
        eprintln!("skipping: Redis unavailable");
        return;
    };
    let mut redis = match client.get_connection_manager().await {
        Ok(manager) => manager,
        Err(_) => {
            eprintln!("skipping: Redis unavailable");
            return;
        }
    };

    let fixture = report_fixture();
    let seed = &fixture["seed"];

    let account_ids: Vec<i64> = seed["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_i64().unwrap())
        .collect();
    let rule_ids: Vec<i64> = seed["rules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_i64().unwrap())
        .collect();
    let status_ids: Vec<i64> = seed["statuses"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_i64().unwrap())
        .collect();
    let media_ids: Vec<i64> = seed["media_attachments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_i64().unwrap())
        .collect();

    let cleanup = |pool: sqlx::PgPool,
                   account_ids: Vec<i64>,
                   status_ids: Vec<i64>,
                   media_ids: Vec<i64>,
                   rule_ids: Vec<i64>| async move {
        sqlx::query(
            "DELETE FROM reports WHERE account_id = ANY($1) OR target_account_id = ANY($1)",
        )
        .bind(&account_ids)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("DELETE FROM media_attachments WHERE id = ANY($1)")
            .bind(&media_ids)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM statuses WHERE id = ANY($1)")
            .bind(&status_ids)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM rules WHERE id = ANY($1)")
            .bind(&rule_ids)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
            .bind(&account_ids)
            .execute(&pool)
            .await
            .unwrap();
    };
    cleanup(
        pool.clone(),
        account_ids.clone(),
        status_ids.clone(),
        media_ids.clone(),
        rule_ids.clone(),
    )
    .await;

    for row in seed["accounts"].as_array().unwrap() {
        sqlx::query(
            "INSERT INTO accounts (id, username, created_at, updated_at) VALUES ($1, $2, NOW(), NOW())",
        )
        .bind(row["id"].as_i64().unwrap())
        .bind(row["username"].as_str().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    }
    for row in seed["rules"].as_array().unwrap() {
        let deleted_at_clause = if row["discarded"].as_bool().unwrap() {
            "NOW()"
        } else {
            "NULL"
        };
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "INSERT INTO rules (id, text, hint, created_at, updated_at, deleted_at) \
             VALUES ($1, 'x', '', NOW(), NOW(), {deleted_at_clause})"
        )))
        .bind(row["id"].as_i64().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    }
    for row in seed["statuses"].as_array().unwrap() {
        let ordered: Option<Vec<i64>> = row["ordered_media_attachment_ids"]
            .as_array()
            .map(|ids| ids.iter().map(|id| id.as_i64().unwrap()).collect());
        sqlx::query(
            "INSERT INTO statuses (id, account_id, text, created_at, updated_at, ordered_media_attachment_ids) \
             VALUES ($1, $2, 's', NOW(), NOW(), $3)",
        )
        .bind(row["id"].as_i64().unwrap())
        .bind(row["account_id"].as_i64().unwrap())
        .bind(&ordered)
        .execute(&pool)
        .await
        .unwrap();
    }
    for row in seed["media_attachments"].as_array().unwrap() {
        sqlx::query(
            "INSERT INTO media_attachments (id, status_id, account_id, created_at, updated_at) \
             VALUES ($1, $2, $3, NOW(), NOW())",
        )
        .bind(row["id"].as_i64().unwrap())
        .bind(row["status_id"].as_i64().unwrap())
        .bind(row["account_id"].as_i64().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    }

    let reporter_id = fixture["reporter_id"].as_i64().unwrap();
    let target_id = fixture["target_id"].as_i64().unwrap();
    let sibling_target_id = fixture["sibling_target_id"].as_i64().unwrap();
    let lonely_target_id = fixture["lonely_target_id"].as_i64().unwrap();

    for case in fixture["media_count_cases"].as_array().unwrap() {
        let label = case["label"].as_str().unwrap();
        let case_status_ids: Vec<i64> = case["status_ids"]
            .as_array()
            .unwrap()
            .iter()
            .map(|id| id.as_i64().unwrap())
            .collect();
        let expected: i64 = case["expected_count"].as_i64().unwrap();

        let report = Report::create(
            &pool,
            &mut redis,
            NewReport {
                account_id: reporter_id,
                target_account_id: target_id,
                application_id: None,
                category: Category::Spam,
                comment: String::new(),
                is_local: true,
                rule_ids: None,
                status_ids: case_status_ids,
                forwarded: None,
                uri: None,
            },
            "https://test.host/",
        )
        .await
        .unwrap_or_else(|error| panic!("[{label}] Report::create: {error}"));

        let got = report
            .media_attachments_count(&pool)
            .await
            .unwrap_or_else(|error| panic!("[{label}] media_attachments_count: {error}"));
        assert_eq!(got, expected, "[{label}] media_attachments_count");
    }

    let sib_a = Report::create(
        &pool,
        &mut redis,
        NewReport {
            account_id: reporter_id,
            target_account_id: sibling_target_id,
            application_id: None,
            category: Category::Spam,
            comment: String::new(),
            is_local: true,
            rule_ids: None,
            status_ids: Vec::new(),
            forwarded: None,
            uri: None,
        },
        "https://test.host/",
    )
    .await
    .unwrap();
    let sib_b = Report::create(
        &pool,
        &mut redis,
        NewReport {
            account_id: reporter_id,
            target_account_id: sibling_target_id,
            application_id: None,
            category: Category::Spam,
            comment: String::new(),
            is_local: true,
            rule_ids: None,
            status_ids: Vec::new(),
            forwarded: None,
            uri: None,
        },
        "https://test.host/",
    )
    .await
    .unwrap();
    let unrelated = Report::create(
        &pool,
        &mut redis,
        NewReport {
            account_id: reporter_id,
            target_account_id: lonely_target_id,
            application_id: None,
            category: Category::Spam,
            comment: String::new(),
            is_local: true,
            rule_ids: None,
            status_ids: Vec::new(),
            forwarded: None,
            uri: None,
        },
        "https://test.host/",
    )
    .await
    .unwrap();

    let before = fixture["sibling_cases"][0]["expected"].as_bool().unwrap();
    let after = fixture["sibling_cases"][1]["expected"].as_bool().unwrap();
    let lonely = fixture["sibling_cases"][2]["expected"].as_bool().unwrap();

    assert_eq!(
        sib_a.unresolved_siblings(&pool).await.unwrap(),
        before,
        "before_sibling_resolved"
    );
    let sib_b = sib_b.resolve(&pool, reporter_id).await.unwrap();
    assert!(sib_b.is_action_taken());
    assert_eq!(
        sib_a.unresolved_siblings(&pool).await.unwrap(),
        after,
        "after_sibling_resolved"
    );
    assert_eq!(
        unrelated.unresolved_siblings(&pool).await.unwrap(),
        lonely,
        "no_siblings_different_target"
    );

    let assigned = unrelated.assign_to_self(&pool, reporter_id).await.unwrap();
    assert_eq!(assigned.assigned_account_id, Some(reporter_id));
    let unassigned = assigned.unassign(&pool).await.unwrap();
    assert_eq!(unassigned.assigned_account_id, None);
    let resolved = unassigned.resolve(&pool, reporter_id).await.unwrap();
    assert!(resolved.is_action_taken());
    let reopened = resolved.unresolve(&pool).await.unwrap();
    assert!(reopened.is_unresolved());

    let rejected = Report::create(
        &pool,
        &mut redis,
        NewReport {
            account_id: reporter_id,
            target_account_id: target_id,
            application_id: None,
            category: Category::Violation,
            comment: String::new(),
            is_local: true,
            rule_ids: Some(vec![rule_ids[0], 99_999_999]),
            status_ids: Vec::new(),
            forwarded: None,
            uri: None,
        },
        "https://test.host/",
    )
    .await;
    assert!(
        rejected.is_err(),
        "an unknown rule id must reject the create"
    );

    let found = Report::find(&pool, unrelated.id).await.unwrap();
    assert_eq!(found.id, unrelated.id);
    assert_eq!(
        Report::find(&pool, -1).await.unwrap_err().to_string(),
        "record not found"
    );

    cleanup(pool, account_ids, status_ids, media_ids, rule_ids).await;
}
