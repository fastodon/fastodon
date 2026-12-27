use mastodon::app::controllers::api::fasp::base_controller::{self, Rendered};
use mastodon::app::controllers::api::fasp::data_sharing::v0::backfill_requests_controller as backfill;
use mastodon::models::fasp::subscription::Threshold;
use mastodon::support::action_dispatch::mime;
use serde_json::{json, Value};

fn document() -> Value {
    serde_json::from_str(include_str!("fixtures/fasp_endpoints.json")).expect("valid JSON")
}

fn case(name: &str) -> Value {
    document()["cases"]
        .as_array()
        .expect("cases")
        .iter()
        .find(|entry| entry["name"] == name)
        .unwrap_or_else(|| panic!("no case {name}"))
        .clone()
}

fn assert_shape(name: &str, rendered: &Rendered, signed: bool) {
    let expected = case(name);
    assert_eq!(
        i64::from(rendered.status),
        expected["status"].as_i64().expect("status"),
        "status for {name}"
    );
    assert_eq!(
        rendered.content_type.as_deref(),
        expected["content_type"].as_str(),
        "content type for {name}"
    );
    assert_eq!(
        expected["cache_control"].as_str(),
        Some(mastodon::app::controllers::application_controller::CACHE_CONTROL),
        "cache control for {name}"
    );
    assert_eq!(
        expected["signed"].as_bool().expect("signed"),
        signed,
        "signing for {name}"
    );
    if signed {
        assert_eq!(
            expected["content_digest"].as_str(),
            Some(base_controller::content_digest(&rendered.body).as_str()),
            "content digest for {name}"
        );
    }
}

fn reencoded(name: &str, status: u16) -> Rendered {
    let expected = case(name);
    let parsed: Value =
        serde_json::from_str(expected["body"].as_str().expect("body")).expect("valid JSON body");
    Rendered::json(status, &parsed)
}

fn assert_body(name: &str, rendered: &Rendered) {
    let expected = case(name);
    assert_eq!(
        String::from_utf8_lossy(&rendered.body),
        expected["body"].as_str().expect("body"),
        "body for {name}"
    );
}

#[test]
fn the_fasp_responses_carry_the_status_and_content_type_rails_sends() {
    let json_format = mime::json();

    let registration = reencoded("registration_create", 200);
    assert_shape("registration_create", &registration, true);
    assert_body("registration_create", &registration);

    let created = reencoded("backfill_requests_create", 201);
    assert_shape("backfill_requests_create", &created, true);
    assert_body("backfill_requests_create", &created);

    let invalid = Rendered::head(422, Some(&json_format));
    assert_shape("backfill_requests_invalid", &invalid, true);
    assert_body("backfill_requests_invalid", &invalid);
    assert_shape("backfill_requests_missing_category", &invalid, true);

    let unauthorized = Rendered::head(401, Some(&json_format));
    assert_shape("backfill_requests_bad_digest", &unauthorized, false);
    assert_body("backfill_requests_bad_digest", &unauthorized);
    assert_shape("backfill_requests_unsigned", &unauthorized, false);

    let not_acceptable = Rendered {
        status: 406,
        body: Vec::new(),
        content_type: Some("text/html; charset=utf-8".to_owned()),
    };
    assert_shape("backfill_requests_html_accept", &not_acceptable, false);

    let no_content = Rendered::head(204, None);
    assert_shape("continuations_create", &no_content, true);
    assert_body("continuations_create", &no_content);
    assert_shape("event_subscriptions_destroy", &no_content, true);

    let not_found = base_controller::error_json(404);
    assert_shape("continuations_missing", &not_found, false);
    assert_body("continuations_missing", &not_found);

    let subscribed = reencoded("event_subscriptions_create", 201);
    assert_shape("event_subscriptions_create", &subscribed, true);
    assert_body("event_subscriptions_create", &subscribed);

    let callback = Rendered::head(201, Some(&json_format));
    assert_shape("debug_callback_create", &callback, true);
    assert_body("debug_callback_create", &callback);
}

#[test]
fn the_fasp_request_bodies_land_in_the_columns_rails_writes() {
    let document = document();

    let backfill_request = &document["stored_backfill_request"];
    let (max_count, is_number) = backfill::integer_param(Some("10"));
    assert_eq!(
        i64::from(max_count.expect("max count")),
        backfill_request["max_count"].as_i64().expect("max count")
    );
    assert!(is_number);
    assert_eq!(backfill_request["category"], json!("account"));
    assert_eq!(backfill_request["fulfilled"], json!(false));
    assert_eq!(backfill_request["cursor"], Value::Null);

    let threshold = Threshold::from_json(&json!({ "timeframe": 5 }));
    let subscription = &document["stored_subscription"];
    assert_eq!(
        threshold.timeframe.map(i64::from),
        subscription["threshold_timeframe"].as_i64()
    );
    assert_eq!(
        threshold.shares.map(i64::from),
        subscription["threshold_shares"].as_i64()
    );
    assert_eq!(
        threshold.likes.map(i64::from),
        subscription["threshold_likes"].as_i64()
    );
    assert_eq!(
        threshold.replies.map(i64::from),
        subscription["threshold_replies"].as_i64()
    );
    assert_eq!(
        backfill::integer_cast("25").map(i64::from),
        subscription["max_batch_size"].as_i64()
    );
    assert_eq!(subscription["category"], json!("content"));
    assert_eq!(subscription["subscription_type"], json!("lifecycle"));

    assert_eq!(
        document["stored_debug_callback"]["request_body"],
        json!("{\"hello\":\"world\"}")
    );
}
