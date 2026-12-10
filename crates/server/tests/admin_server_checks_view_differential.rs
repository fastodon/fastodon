use std::collections::HashMap;

use chrono::{NaiveDate, NaiveDateTime};
use mastodon::app::serializers::{ap_serializer, rest_serializer};
use mastodon::app::views::admin::server_checks::index::{self, Index};
use mastodon::config::Routes;
use mastodon::models::admin_server_check::{ServerCheck, Severity, Status};
use serde_json::{json, Value};

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    page_title: String,
    heading: String,
}

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/admin_server_checks.json")).expect("fixture parses")
}

fn page(fixture: &Value, name: &str) -> Page {
    serde_json::from_value(fixture[name].clone()).expect("page case")
}

fn checked_at() -> NaiveDateTime {
    NaiveDate::from_ymd_opt(2026, 12, 7)
        .unwrap()
        .and_hms_opt(9, 30, 15)
        .unwrap()
}

fn check(
    key: &str,
    status: Status,
    severity: Severity,
    ignored: bool,
    data: Value,
    checked: bool,
) -> ServerCheck {
    ServerCheck {
        status,
        severity,
        ignored,
        data: Some(data),
        checked_at: checked.then(checked_at),
        ..ServerCheck::new(key)
    }
}

fn checks() -> Vec<ServerCheck> {
    use Severity::*;
    use Status::*;
    vec![
        check(
            "software_version",
            Pending,
            Critical,
            false,
            json!({"reason": "urgent"}),
            true,
        ),
        check("rules", Pending, Warning, false, json!({}), true),
        check(
            "elastic_search",
            Pending,
            Warning,
            false,
            json!({"reason": "version_check", "running_version": "6.8.0 <beta>", "required_version": "7.x"}),
            true,
        ),
        check(
            "media_privacy",
            Error,
            Critical,
            false,
            json!({"error": "Connection refused <host>"}),
            true,
        ),
        check(
            "database_schema",
            Unprocessed,
            Critical,
            false,
            json!({}),
            false,
        ),
        check("sidekiq_process", Ok, Critical, false, json!({}), true),
        check(
            "media_privacy",
            Pending,
            Suggestion,
            true,
            json!({"reason": "upload_check_privacy_error_object_storage"}),
            true,
        ),
    ]
}

fn extra_checks() -> Vec<ServerCheck> {
    use Severity::*;
    use Status::*;
    vec![
        check(
            "sidekiq_process",
            Pending,
            Critical,
            false,
            json!({"missing_queues": ["push", "ingress"], "missing_queues_str": "push, ingress"}),
            true,
        ),
        check(
            "elastic_search",
            Pending,
            Warning,
            false,
            json!({"reason": "index_mismatch", "mismatched_indexes": ["accounts", "tags"], "mismatched_indexes_str": "accounts tags"}),
            true,
        ),
        check(
            "elastic_search",
            Pending,
            Warning,
            false,
            json!({"reason": "preset"}),
            true,
        ),
        check("elastic_search", Running, Warning, false, json!({}), true),
        check(
            "media_privacy",
            Pending,
            Critical,
            false,
            json!({"reason": "upload_check_privacy_error"}),
            true,
        ),
        check("software_version", Ok, Warning, false, json!({}), true),
    ]
}

/// The harness's `material_symbol` stub.
fn material_symbol(icon: &str) -> String {
    format!("<svg class=\"icon material-{icon}\"></svg> ")
}

fn render(checks: &[ServerCheck]) -> String {
    let routes = Routes::new("local.example", true);
    index::render(&Index {
        locale: "en",
        routes: &routes,
        checks,
        material_symbol: &material_symbol,
    })
    .expect("renders")
}

#[test]
fn the_server_checks_index_matches_the_haml_oracle() {
    let fixture = fixture();
    for (name, checks) in [
        ("index", checks()),
        ("index_extra", extra_checks()),
        ("index_empty", Vec::new()),
    ] {
        let expected = page(&fixture, name);
        assert_eq!(render(&checks), expected.body, "{name}");
        assert_eq!(index::page_title("en"), expected.page_title, "{name}");
        assert_eq!(index::heading("en"), expected.heading, "{name}");
    }
}

#[test]
fn the_serializer_texts_match_the_helper_through_i18n_t() {
    let fixture = fixture();
    let routes = Routes::new("local.example", true);
    let expected = fixture["serialized"].as_array().expect("serialized cases");
    let all: Vec<ServerCheck> = checks().into_iter().chain(extra_checks()).collect();
    assert_eq!(all.len(), expected.len());
    for (check, expected) in all.iter().zip(expected) {
        let doc =
            ap_serializer::render_rest(&rest_serializer::admin_server_check(check, "en", &routes));
        for field in [
            "key",
            "status",
            "category",
            "title",
            "explanation",
            "setup_url",
        ] {
            assert_eq!(doc[field], expected[field], "{} {field}", check.key);
        }
        assert_eq!(
            check.data.as_ref(),
            Some(&expected["data"]),
            "{}",
            check.key
        );
        assert_eq!(doc["ignored"], json!(check.ignored));
        assert_eq!(doc["severity"], json!(check.severity.name()));
        assert_eq!(
            doc["checked_at"],
            if check.checked_at.is_some() {
                json!("2026-12-07T09:30:15.000Z")
            } else {
                Value::Null
            }
        );
    }
}

#[test]
fn the_dashboard_warning_matches_the_haml_oracle() {
    let fixture: HashMap<String, Value> =
        serde_json::from_value(fixture()).expect("fixture is an object");
    let routes = Routes::new("local.example", true);
    for (name, count) in [
        ("dashboard_one", 1),
        ("dashboard_many", 3),
        ("dashboard_none", 0),
    ] {
        assert_eq!(
            Value::String(index::dashboard_warning("en", &routes, count)),
            fixture[name],
            "{name}"
        );
    }
}
