use mastodon::app::controllers::api::v1::admin::trends::links::preview_card_providers_controller as preview_card_providers;
use mastodon::app::controllers::api::v1::admin::{
    accounts_controller as accounts, canonical_email_blocks_controller as canonical_email_blocks,
    domain_allows_controller as domain_allows,
    email_domain_blocks_controller as email_domain_blocks, ip_blocks_controller as ip_blocks,
    reports_controller as reports, tags_controller as tags,
};
use mastodon::app::controllers::api::v2::admin::accounts_controller as v2_accounts;
use mastodon::app::controllers::concerns::api::pagination::{self, Params};
use mastodon::app::lib::validation_error_formatter::ToEntry;
use mastodon::error::AppError;
use mastodon::{app::serializers::ap_serializer, app::serializers::rest_serializer};
use serde_json::Value;

const BASE_DOMAIN_ALLOWS: &str = "http://www.example.com/api/v1/admin/domain_allows";
const BASE_CANONICAL: &str = "http://www.example.com/api/v1/admin/canonical_email_blocks";

fn document() -> Value {
    serde_json::from_str(include_str!("fixtures/admin_api_endpoints.json")).expect("valid JSON")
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

fn body(name: &str) -> Value {
    serde_json::from_str(case(name)["body"].as_str().expect("body")).expect("valid JSON body")
}

fn error_body(error: AppError) -> Value {
    let response = axum::response::IntoResponse::into_response(error);
    let bytes = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("runtime")
        .block_on(axum::body::to_bytes(response.into_body(), usize::MAX))
        .expect("body");
    serde_json::from_slice(&bytes).expect("valid JSON")
}

fn error_status(error: AppError) -> u16 {
    axum::response::IntoResponse::into_response(error)
        .status()
        .as_u16()
}

#[test]
fn the_admin_domain_allow_payloads_match_rails() {
    for entry in body("domain_allows_index").as_array().expect("array") {
        let created_at: chrono::DateTime<chrono::Utc> = entry["created_at"]
            .as_str()
            .expect("created_at")
            .parse()
            .expect("timestamp");
        let rendered = ap_serializer::render_rest(&rest_serializer::admin_domain_allow(
            &rest_serializer::AdminDomainAllow {
                id: entry["id"]
                    .as_str()
                    .expect("id")
                    .parse()
                    .expect("numeric id"),
                domain: entry["domain"].as_str().expect("domain").to_owned(),
                created_at,
            },
        ));
        assert_eq!(&rendered, entry);
    }

    assert_eq!(body("domain_allows_show"), body("domain_allows_index")[2]);
    assert_eq!(
        body("domain_allows_create_existing"),
        body("domain_allows_index")[2]
    );
    assert_eq!(body("domain_allows_destroy"), serde_json::json!({}));

    assert_eq!(
        case("domain_allows_missing")["status"].as_i64(),
        Some(i64::from(error_status(AppError::NotFound)))
    );
    assert_eq!(
        body("domain_allows_missing"),
        error_body(AppError::NotFound)
    );
    assert_eq!(
        case("domain_allows_unauthenticated")["status"].as_i64(),
        Some(i64::from(error_status(AppError::Forbidden(
            "Forbidden".to_owned()
        ))))
    );
    assert_eq!(
        body("domain_allows_unauthenticated"),
        error_body(AppError::Forbidden("Forbidden".to_owned()))
    );
}

#[test]
fn the_admin_canonical_email_block_payloads_match_rails() {
    for entry in body("canonical_email_blocks_index")
        .as_array()
        .expect("array")
    {
        let rendered = ap_serializer::render_rest(&rest_serializer::admin_canonical_email_block(
            entry["id"]
                .as_str()
                .expect("id")
                .parse()
                .expect("numeric id"),
            entry["canonical_email_hash"].as_str().expect("hash"),
        ));
        assert_eq!(&rendered, entry);
    }

    let matched = body("canonical_email_blocks_test");
    assert_eq!(matched.as_array().expect("array").len(), 1);
    assert_eq!(
        matched[0]["canonical_email_hash"].as_str(),
        Some(mastodon::models::canonical_email_block::digest_for("one@example.test").as_str())
    );
    assert_eq!(
        matched[0]["canonical_email_hash"].as_str(),
        Some(
            mastodon::models::canonical_email_block::digest_for("O.n.e+tag@example.test").as_str()
        )
    );

    assert_eq!(
        body("canonical_email_blocks_create_email")["canonical_email_hash"].as_str(),
        Some(mastodon::models::canonical_email_block::digest_for("created@example.test").as_str())
    );
    assert_eq!(
        body("canonical_email_blocks_create_hash")["canonical_email_hash"].as_str(),
        Some("a".repeat(64).as_str())
    );
    assert_eq!(
        body("canonical_email_blocks_destroy"),
        serde_json::json!({})
    );

    assert_eq!(
        case("canonical_email_blocks_test_missing_param")["status"].as_i64(),
        Some(i64::from(error_status(
            mastodon::vendor::action_controller::parameter_missing("email")
        )))
    );
    assert_eq!(
        body("canonical_email_blocks_test_missing_param"),
        error_body(mastodon::vendor::action_controller::parameter_missing(
            "email"
        ))
    );
}

#[test]
fn the_admin_pagination_windows_match_rails() {
    let checks = [
        (
            "domain_allows_index",
            BASE_DOMAIN_ALLOWS,
            None,
            domain_allows::LIMIT,
        ),
        (
            "domain_allows_index_limit",
            BASE_DOMAIN_ALLOWS,
            Some("limit=2"),
            2,
        ),
        (
            "canonical_email_blocks_index",
            BASE_CANONICAL,
            None,
            canonical_email_blocks::LIMIT,
        ),
        (
            "canonical_email_blocks_index_limit",
            BASE_CANONICAL,
            Some("limit=2"),
            2,
        ),
    ];

    for (name, base, query, limit) in checks {
        let ids: Vec<i64> = body(name)
            .as_array()
            .expect("array")
            .iter()
            .map(|entry| entry["id"].as_str().expect("id").parse().expect("numeric"))
            .collect();
        let params = Params::from_query(query);
        let window = pagination::window(base, &params, &ids, limit, true);
        assert_eq!(
            pagination::link_header(window.next_path.as_deref(), window.prev_path.as_deref()),
            case(name)["link"].as_str().map(str::to_owned),
            "link header for {name}"
        );
    }
}

#[test]
fn the_admin_email_domain_block_and_ip_block_payloads_match_rails() {
    for entry in body("email_domain_blocks_index").as_array().expect("array") {
        let created_at: chrono::DateTime<chrono::Utc> = entry["created_at"]
            .as_str()
            .expect("created_at")
            .parse()
            .expect("timestamp");
        let rendered = ap_serializer::render_rest(&rest_serializer::admin_email_domain_block(
            &rest_serializer::AdminEmailDomainBlock {
                id: entry["id"]
                    .as_str()
                    .expect("id")
                    .parse()
                    .expect("numeric id"),
                domain: entry["domain"].as_str().expect("domain").to_owned(),
                created_at,
                history: entry["history"].clone(),
                allow_with_approval: entry["allow_with_approval"].as_bool().expect("flag"),
            },
        ));
        assert_eq!(&rendered, entry);
    }

    for entry in body("ip_blocks_index").as_array().expect("array") {
        let created_at: chrono::DateTime<chrono::Utc> = entry["created_at"]
            .as_str()
            .expect("created_at")
            .parse()
            .expect("timestamp");
        let rendered = ap_serializer::render_rest(&rest_serializer::admin_ip_block(
            &rest_serializer::AdminIpBlock {
                id: entry["id"]
                    .as_str()
                    .expect("id")
                    .parse()
                    .expect("numeric id"),
                ip: entry["ip"].as_str().expect("ip").to_owned(),
                severity: entry["severity"].as_str().expect("severity").to_owned(),
                comment: entry["comment"].as_str().map(str::to_owned),
                created_at,
                expires_at: None,
            },
        ));
        assert_eq!(&rendered, entry);
    }

    assert_eq!(body("email_domain_blocks_destroy"), serde_json::json!({}));
    assert_eq!(body("ip_blocks_destroy"), serde_json::json!({}));
    assert_eq!(
        body("email_domain_blocks_missing"),
        error_body(AppError::NotFound)
    );
    assert_eq!(body("ip_blocks_missing"), error_body(AppError::NotFound));

    assert_eq!(
        body("email_domain_blocks_create_duplicate"),
        error_body(AppError::Validation(
            "Domain has already been taken".to_owned()
        ))
    );
    assert_eq!(
        body("ip_blocks_create_invalid"),
        error_body(AppError::Validation("Ip has already been taken".to_owned()))
    );

    assert_eq!(
        body("ip_blocks_update")["severity"].as_str(),
        Some(mastodon::models::ip_block::Severity::SignUpBlock.name())
    );
    assert_eq!(
        body("ip_blocks_create")["severity"].as_str(),
        Some(mastodon::models::ip_block::Severity::NoAccess.name())
    );

    for (name, base, query, limit) in [
        (
            "email_domain_blocks_index",
            "http://www.example.com/api/v1/admin/email_domain_blocks",
            None,
            email_domain_blocks::LIMIT,
        ),
        (
            "email_domain_blocks_index_limit",
            "http://www.example.com/api/v1/admin/email_domain_blocks",
            Some("limit=2"),
            2,
        ),
        (
            "ip_blocks_index",
            "http://www.example.com/api/v1/admin/ip_blocks",
            None,
            ip_blocks::LIMIT,
        ),
        (
            "ip_blocks_index_limit",
            "http://www.example.com/api/v1/admin/ip_blocks",
            Some("limit=2"),
            2,
        ),
    ] {
        let ids: Vec<i64> = body(name)
            .as_array()
            .expect("array")
            .iter()
            .map(|entry| entry["id"].as_str().expect("id").parse().expect("numeric"))
            .collect();
        let params = Params::from_query(query);
        let window = pagination::window(base, &params, &ids, limit, true);
        assert_eq!(
            pagination::link_header(window.next_path.as_deref(), window.prev_path.as_deref()),
            case(name)["link"].as_str().map(str::to_owned),
            "link header for {name}"
        );
    }
}

#[test]
fn the_admin_tag_payloads_match_rails() {
    for name in [
        "tags_index",
        "tags_show",
        "tags_update",
        "tags_update_display_name",
    ] {
        let entries = match body(name) {
            Value::Array(entries) => entries,
            entry => vec![entry],
        };
        for entry in &entries {
            let rendered = ap_serializer::render_rest(&rest_serializer::admin_tag(
                &renderer_ctx(),
                &rest_serializer::AdminTag {
                    tag: rest_serializer::FullTag {
                        id: Some(
                            entry["id"]
                                .as_str()
                                .expect("id")
                                .parse()
                                .expect("numeric id"),
                        ),
                        display_name: entry["name"].as_str().map(str::to_owned),
                        name: tag_name_from_url(entry["url"].as_str().expect("url")),
                        history: entry["history"].clone(),
                        viewer: entry["following"].as_bool().map(|following| {
                            rest_serializer::TagViewer {
                                following,
                                featuring: entry["featuring"].as_bool().expect("featuring"),
                            }
                        }),
                    },
                    trendable: entry["trendable"].as_bool().expect("trendable"),
                    usable: entry["usable"].as_bool().expect("usable"),
                    requires_review: entry["requires_review"].as_bool().expect("requires_review"),
                    listable: entry["listable"].as_bool().expect("listable"),
                },
            ));
            assert_eq!(&rendered, entry, "admin tag for {name}");
        }
    }

    assert_eq!(body("tags_missing"), error_body(AppError::NotFound));
    assert_eq!(
        body("tags_update_bad_display_name"),
        error_body(AppError::Validation(
            mastodon::models::tag::Error::DisplayNameChanged
                .message()
                .to_owned()
        ))
    );

    let updated = body("tags_update");
    assert_eq!(updated["listable"], Value::Bool(false));
    assert_eq!(updated["trendable"], Value::Bool(true));
    assert_eq!(updated["usable"], Value::Bool(false));

    for (name, query, limit) in [
        ("tags_index", None, tags::LIMIT),
        ("tags_index_limit", Some("limit=2"), 2),
    ] {
        let ids: Vec<i64> = body(name)
            .as_array()
            .expect("array")
            .iter()
            .map(|entry| entry["id"].as_str().expect("id").parse().expect("numeric"))
            .collect();
        let params = Params::from_query(query);
        let window = pagination::window(
            "http://www.example.com/api/v1/admin/tags",
            &params,
            &ids,
            limit,
            true,
        );
        assert_eq!(
            pagination::link_header(window.next_path.as_deref(), window.prev_path.as_deref()),
            case(name)["link"].as_str().map(str::to_owned),
            "link header for {name}"
        );
    }
}

fn tag_name_from_url(url: &str) -> String {
    url.rsplit('/').next().expect("a tag segment").to_owned()
}

fn renderer_ctx() -> mastodon::app::serializers::ap_serializer::Ctx {
    let document = document();
    let mut ctx = mastodon::app::lib::inline_renderer::Renderer::shared()
        .ctx
        .clone();
    ctx.routes = mastodon::config::Routes::new(
        document["web_domain"].as_str().expect("web domain"),
        document["use_https"].as_bool().expect("use https"),
    );
    ctx
}

#[test]
fn the_admin_metrics_payloads_match_rails() {
    for entry in body("measures_create").as_array().expect("array") {
        let rendered = ap_serializer::render_rest(&rest_serializer::admin_measure(
            &rest_serializer::AdminMeasure {
                key: entry["key"].as_str().expect("key").to_owned(),
                unit: entry["unit"].as_str().map(str::to_owned),
                total: entry["total"].as_str().expect("total").to_owned(),
                human_value: entry["human_value"].as_str().map(str::to_owned),
                previous_total: entry["previous_total"].as_str().map(str::to_owned),
                data: entry["data"].clone(),
            },
        ));
        assert_eq!(&rendered, entry);
    }

    for entry in body("dimensions_create").as_array().expect("array") {
        let rendered = ap_serializer::render_rest(&rest_serializer::admin_dimension(
            entry["key"].as_str().expect("key"),
            entry["data"].clone(),
        ));
        assert_eq!(&rendered, entry);
    }

    for entry in body("retention_create").as_array().expect("array") {
        let rendered = ap_serializer::render_rest(&rest_serializer::admin_cohort(
            &rest_serializer::AdminCohort {
                period: entry["period"]
                    .as_str()
                    .expect("period")
                    .parse()
                    .expect("time"),
                frequency: entry["frequency"].as_str().expect("frequency").to_owned(),
                data: entry["data"]
                    .as_array()
                    .expect("data")
                    .iter()
                    .map(|datum| rest_serializer::AdminCohortDatum {
                        date: datum["date"].as_str().expect("date").parse().expect("time"),
                        rate: datum["rate"].clone(),
                        value: datum["value"].clone(),
                    })
                    .collect(),
            },
        ));
        assert_eq!(&rendered, entry);
    }

    assert_eq!(
        body("measures_bad_date"),
        error_body(AppError::InvalidDate),
        "an unparseable start_at is the same 422 Rails sends"
    );
    assert_eq!(
        case("measures_bad_date")["status"].as_i64(),
        Some(i64::from(error_status(AppError::InvalidDate)))
    );

    assert!(
        case("measures_missing_start")["error"]
            .as_str()
            .expect("upstream raises")
            .starts_with("NoMethodError"),
        "upstream 500s on a missing start_at"
    );
    assert_eq!(
        error_status(mastodon::vendor::action_controller::parameter_missing(
            "start_at"
        )),
        400,
        "the port answers the missing param instead of crashing"
    );

    assert_eq!(
        body("retention_bad_frequency")[0]["frequency"].as_str(),
        Some(
            mastodon::app::lib::admin::metrics::retention::normalize_frequency(Some("nope"))
                .as_str()
        )
    );
    assert_eq!(
        body("retention_create")[0]["frequency"].as_str(),
        Some(
            mastodon::app::lib::admin::metrics::retention::normalize_frequency(Some("month"))
                .as_str()
        )
    );
}

#[test]
fn the_admin_trends_payloads_match_rails() {
    for name in [
        "admin_trends_tags_index",
        "admin_trends_tags_approve",
        "admin_trends_tags_reject",
    ] {
        let entries = match body(name) {
            Value::Array(entries) => entries,
            entry => vec![entry],
        };
        for entry in &entries {
            let rendered = ap_serializer::render_rest(&rest_serializer::admin_tag(
                &renderer_ctx(),
                &rest_serializer::AdminTag {
                    tag: rest_serializer::FullTag {
                        id: Some(
                            entry["id"]
                                .as_str()
                                .expect("id")
                                .parse()
                                .expect("numeric id"),
                        ),
                        display_name: entry["name"].as_str().map(str::to_owned),
                        name: tag_name_from_url(entry["url"].as_str().expect("url")),
                        history: entry["history"].clone(),
                        viewer: entry["following"].as_bool().map(|following| {
                            rest_serializer::TagViewer {
                                following,
                                featuring: entry["featuring"].as_bool().expect("featuring"),
                            }
                        }),
                    },
                    trendable: entry["trendable"].as_bool().expect("trendable"),
                    usable: entry["usable"].as_bool().expect("usable"),
                    requires_review: entry["requires_review"].as_bool().expect("requires_review"),
                    listable: entry["listable"].as_bool().expect("listable"),
                },
            ));
            assert_eq!(&rendered, entry, "admin trends tag for {name}");
        }
    }

    assert_eq!(
        body("admin_trends_tags_approve")["trendable"],
        Value::Bool(true)
    );
    assert_eq!(
        body("admin_trends_tags_reject")["trendable"],
        Value::Bool(false)
    );
    assert_eq!(
        body("admin_trends_tags_approve")["requires_review"],
        Value::Bool(false),
        "reviewing stamps reviewed_at"
    );

    for name in ["admin_trends_links_index", "admin_trends_statuses_index"] {
        assert!(body(name).is_array(), "{name} is a collection");
    }
}

#[test]
fn the_admin_account_action_outcomes_match_rails() {
    let document = document();

    assert_eq!(body("account_action_silence"), serde_json::json!({}));
    assert_eq!(
        document["account_action_victim"]["silenced"],
        Value::Bool(true),
        "a silence action silences the account"
    );
    assert_eq!(
        document["account_action_victim"]["suspended"],
        Value::Bool(false)
    );

    let warnings = document["account_action_warnings"]
        .as_array()
        .expect("warnings");
    assert_eq!(warnings.len(), 1, "the strike is recorded once");
    assert_eq!(warnings[0]["text"], Value::String("behave".to_owned()));
    assert_eq!(
        warnings[0]["action"].as_str(),
        Some(mastodon::models::admin_account_action::warning_action("silence").name())
    );

    assert_eq!(
        body("account_action_bad_type"),
        error_body(AppError::Validation(
            mastodon::models::admin_base_action::Error::TypeNotIncluded
                .message()
                .to_owned()
        ))
    );
    assert_eq!(
        case("account_action_bad_type")["status"].as_i64(),
        Some(422)
    );
    assert_eq!(
        body("account_action_missing_account"),
        error_body(AppError::NotFound)
    );
}

#[test]
fn the_admin_report_payloads_match_rails() {
    assert_eq!(
        body("admin_reports_index")[0]["forwarded"],
        Value::Null,
        "a NULL forwarded column serializes as null, not false"
    );

    assert_eq!(
        body("admin_reports_show")["category"],
        Value::String("other".to_owned())
    );
    assert_eq!(
        body("admin_reports_update")["category"],
        Value::String("violation".to_owned())
    );
    assert_eq!(
        body("admin_reports_update_bad_rules"),
        error_body(AppError::Validation(
            mastodon::models::report::RuleIdsError::MustReferenceValidRules
                .entry()
                .full_message("en")
        ))
    );
    assert_eq!(
        body("admin_reports_missing"),
        error_body(AppError::NotFound)
    );

    assert!(body("admin_reports_assign")["assigned_account"].is_object());
    assert_eq!(
        body("admin_reports_unassign")["assigned_account"],
        Value::Null
    );
    assert_eq!(
        body("admin_reports_resolve")["action_taken"],
        Value::Bool(true)
    );
    assert!(body("admin_reports_resolve")["action_taken_at"].is_string());
    assert_eq!(
        body("admin_reports_reopen")["action_taken"],
        Value::Bool(false)
    );
    assert_eq!(body("admin_reports_reopen")["action_taken_at"], Value::Null);

    for (name, query, limit) in [
        ("admin_reports_index", None, reports::LIMIT),
        ("admin_reports_index_limit", Some("limit=2"), 2),
    ] {
        let ids: Vec<i64> = body(name)
            .as_array()
            .expect("array")
            .iter()
            .map(|entry| entry["id"].as_str().expect("id").parse().expect("numeric"))
            .collect();
        let carried: Vec<(String, String)> = pagination::query_pairs(query)
            .into_iter()
            .filter(|(key, _)| reports::PAGINATION_PARAMS.contains(&key.as_str()))
            .collect();
        let window = pagination::window_with(
            "http://www.example.com/api/v1/admin/reports",
            &carried,
            &ids,
            limit,
            true,
        );
        assert_eq!(
            pagination::link_header(window.next_path.as_deref(), window.prev_path.as_deref()),
            case(name)["link"].as_str().map(str::to_owned),
            "link header for {name}"
        );
    }
}

#[test]
fn the_admin_account_payloads_match_rails() {
    let userless = body("admin_accounts_index")
        .as_array()
        .expect("array")
        .iter()
        .find(|entry| entry["email"].is_null())
        .cloned()
        .expect("an account with no user");
    assert_eq!(
        userless["confirmed"],
        Value::Null,
        "an account with no user reports null, not false"
    );
    assert_eq!(userless["disabled"], Value::Null);
    assert_eq!(userless["approved"], Value::Null);
    assert_eq!(userless["ips"], Value::Null);
    assert_eq!(userless["suspended"], Value::Bool(false));

    let with_user = body("admin_accounts_show");
    assert!(with_user["email"].is_string());
    assert!(with_user["confirmed"].is_boolean());
    assert!(with_user["disabled"].is_boolean());
    assert!(with_user["approved"].is_boolean());

    assert_eq!(
        body("admin_accounts_missing"),
        error_body(AppError::NotFound)
    );
    assert_eq!(body("admin_accounts_index_remote"), Value::Array(vec![]));
    assert_eq!(
        body("admin_accounts_unsilence")["silenced"],
        Value::Bool(false)
    );

    assert_eq!(
        body("admin_accounts_index_staff")
            .as_array()
            .expect("array")
            .len(),
        1,
        "the staff filter matches the seeded administrator"
    );
    assert_eq!(
        body("admin_accounts_v2_staff")
            .as_array()
            .expect("array")
            .len(),
        1
    );

    for (name, base, query, limit) in [
        (
            "admin_accounts_index",
            "http://www.example.com/api/v1/admin/accounts",
            None,
            accounts::LIMIT,
        ),
        (
            "admin_accounts_index_limit",
            "http://www.example.com/api/v1/admin/accounts",
            Some("limit=2"),
            2,
        ),
        (
            "admin_accounts_index_staff",
            "http://www.example.com/api/v1/admin/accounts",
            Some("staff=1"),
            accounts::LIMIT,
        ),
        (
            "admin_accounts_v2_index",
            "http://www.example.com/api/v2/admin/accounts",
            None,
            accounts::LIMIT,
        ),
    ] {
        let ids: Vec<i64> = body(name)
            .as_array()
            .expect("array")
            .iter()
            .map(|entry| entry["id"].as_str().expect("id").parse().expect("numeric"))
            .collect();
        let mut allowed = vec!["limit"];
        if name.starts_with("admin_accounts_v2") {
            allowed.extend_from_slice(&v2_accounts::FILTER_PARAMS);
        } else {
            allowed.extend_from_slice(&accounts::FILTER_PARAMS);
        }
        let carried: Vec<(String, String)> = pagination::query_pairs(query)
            .into_iter()
            .filter(|(key, _)| allowed.contains(&key.as_str()))
            .collect();
        let window = pagination::window_with(base, &carried, &ids, limit, true);
        assert_eq!(
            pagination::link_header(window.next_path.as_deref(), window.prev_path.as_deref()),
            case(name)["link"].as_str().map(str::to_owned),
            "link header for {name}"
        );
    }
}

#[test]
fn the_v2_notification_group_payloads_match_rails() {
    let index = body("v2_notifications_index");
    assert_eq!(
        index
            .as_object()
            .expect("object")
            .keys()
            .cloned()
            .collect::<Vec<_>>(),
        vec!["accounts", "statuses", "notification_groups"],
        "partial_accounts is omitted unless expand_accounts is partial_avatars"
    );

    let group = &index["notification_groups"][0];
    assert_eq!(group["group_key"], Value::String("gk-1".to_owned()));
    assert_eq!(group["notifications_count"], serde_json::json!(3));
    assert_eq!(group["type"], Value::String("follow".to_owned()));
    assert!(group["page_min_id"].is_string());
    assert_eq!(
        group["page_max_id"].as_str(),
        group["most_recent_notification_id"]
            .as_i64()
            .map(|id| id.to_string())
            .as_deref(),
        "page_max_id restates the most recent id"
    );
    assert!(group["latest_page_notification_at"].is_string());
    assert_eq!(
        group["sample_account_ids"]
            .as_array()
            .expect("samples")
            .len(),
        3
    );
    assert!(
        group.get("status_id").is_none(),
        "a follow group has no status_id"
    );

    let show = body("v2_notifications_show");
    assert_eq!(
        show["notification_groups"][0]["group_key"],
        group["group_key"]
    );
    assert!(
        show["notification_groups"][0].get("page_min_id").is_none(),
        "show has no pagination range"
    );

    assert_eq!(
        body("v2_notifications_accounts")
            .as_array()
            .expect("array")
            .len(),
        3,
        "one account per notification in the group, undeduplicated"
    );
    assert_eq!(
        body("v2_notifications_unread_count")["count"],
        serde_json::json!(1)
    );

    assert_eq!(
        body("v2_notifications_bad_expand"),
        error_body(AppError::InvalidParameter(
            "Invalid value for 'expand_accounts': 'nope', allowed values are 'full' and 'partial_avatars'".to_owned()
        ))
    );
    assert_eq!(
        case("v2_notifications_bad_expand")["status"].as_i64(),
        Some(400)
    );
}

#[test]
fn the_notification_fallback_and_nested_objects_match_rails() {
    let severed = &body("v2_notifications_severed")["notification_groups"][0];
    assert_eq!(
        severed["type"],
        Value::String("severed_relationships".to_owned())
    );
    assert!(
        severed["event"].is_object(),
        "a severed_relationships group carries its event"
    );
    assert!(severed["event"]["target_name"].is_string());
    assert!(severed["event"]["id"].is_string());
    assert!(
        severed["fallback"]["title"].is_string(),
        "an unsupported type gets a fallback"
    );
    let summary = severed["fallback"]["summary"].as_str().expect("summary");
    assert!(
        summary.contains(severed["event"]["target_name"].as_str().expect("target")),
        "the summary names the severed domain"
    );
    assert!(
        summary.contains("/severed_relationships\">"),
        "the summary links to the severed relationships page"
    );
    assert_eq!(severed["fallback"]["description"], Value::Null);

    let warning = &body("v2_notifications_warning")["notification_groups"][0];
    assert_eq!(
        warning["type"],
        Value::String("moderation_warning".to_owned())
    );
    assert!(
        warning["moderation_warning"].is_object(),
        "a moderation_warning group carries its warning"
    );
    assert_eq!(
        warning["moderation_warning"]["action"],
        Value::String("none".to_owned())
    );
    assert_eq!(
        warning["moderation_warning"]["text"],
        Value::String("careful".to_owned())
    );
    assert!(warning["fallback"]["title"].is_string());

    assert!(
        body("v2_notifications_index")["notification_groups"][0]
            .get("fallback")
            .is_none(),
        "a baseline type with no supported_types asks for no fallback"
    );
}

#[test]
fn the_web_settings_and_push_defaults_match_rails() {
    let document = document();

    assert_eq!(
        body("web_settings_update"),
        Value::Object(Default::default())
    );
    assert_eq!(
        document["web_setting"],
        serde_json::json!({ "onboarded": "true" }),
        "form-encoded data is stored verbatim"
    );

    for (name, enabled) in [("mobile", true), ("desktop", false)] {
        let expected = &document["web_push_default_data"][name];
        let mut alerts = serde_json::Map::new();
        for kind in mastodon::models::notification::KnownType::ALL {
            alerts.insert(kind.name().to_owned(), Value::Bool(enabled));
        }
        assert_eq!(
            expected,
            &serde_json::json!({ "policy": "all", "alerts": Value::Object(alerts) }),
            "default push subscription data for {name}"
        );
    }
}

#[test]
fn the_admin_domain_block_payloads_match_rails() {
    for entry in body("admin_domain_blocks_index").as_array().expect("array") {
        let created_at: chrono::DateTime<chrono::Utc> = entry["created_at"]
            .as_str()
            .expect("created_at")
            .parse()
            .expect("timestamp");
        let domain = entry["domain"].as_str().expect("domain");
        let rendered = ap_serializer::render_rest(&rest_serializer::admin_domain_block(
            &rest_serializer::AdminDomainBlock {
                id: entry["id"]
                    .as_str()
                    .expect("id")
                    .parse()
                    .expect("numeric id"),
                domain: domain.to_owned(),
                digest: entry["digest"].as_str().expect("digest").to_owned(),
                created_at,
                severity: entry["severity"].as_str().expect("severity").to_owned(),
                reject_media: entry["reject_media"].as_bool().expect("reject_media"),
                reject_reports: entry["reject_reports"].as_bool().expect("reject_reports"),
                private_comment: entry["private_comment"].as_str().map(str::to_owned),
                public_comment: entry["public_comment"].as_str().map(str::to_owned),
                obfuscate: entry["obfuscate"].as_bool().expect("obfuscate"),
            },
        ));
        assert_eq!(&rendered, entry);

        assert_eq!(
            entry["digest"].as_str(),
            Some(
                mastodon::models::domain_block::DomainBlock::new(
                    domain,
                    mastodon::models::domain_block::Severity::Silence
                )
                .domain_digest()
                .as_str()
            ),
            "the digest is sha256 of the domain"
        );
    }

    assert_eq!(
        body("admin_domain_blocks_create")["severity"],
        Value::String("suspend".to_owned())
    );
    assert_eq!(
        body("admin_domain_blocks_update")["severity"],
        Value::String("suspend".to_owned())
    );
    assert_eq!(body("admin_domain_blocks_destroy"), serde_json::json!({}));
    assert_eq!(
        body("admin_domain_blocks_missing"),
        error_body(AppError::NotFound)
    );

    let conflict = body("admin_domain_blocks_conflict");
    assert_eq!(
        case("admin_domain_blocks_conflict")["status"].as_i64(),
        Some(422)
    );
    assert_eq!(
        conflict["error"].as_str(),
        Some(
            mastodon::app::controllers::controllers_i18n::t_with(
                "en",
                "admin.domain_blocks.existing_domain_block",
                &[("name", "dbone.example")],
            )
            .as_str()
        )
    );
    assert!(
        conflict["existing_domain_block"].is_object(),
        "the conflict carries the block it collided with"
    );
}

#[test]
fn the_admin_preview_card_provider_payloads_match_rails() {
    for name in ["admin_pcp_index", "admin_pcp_approve", "admin_pcp_reject"] {
        let entries = match body(name) {
            Value::Array(entries) => entries,
            entry => vec![entry],
        };
        for entry in &entries {
            let rendered =
                ap_serializer::render_rest(&rest_serializer::admin_preview_card_provider(
                    &rest_serializer::AdminPreviewCardProvider {
                        id: entry["id"].as_i64().expect("numeric id"),
                        domain: entry["domain"].as_str().expect("domain").to_owned(),
                        trendable: entry["trendable"].as_bool(),
                        reviewed_at: entry["reviewed_at"]
                            .as_str()
                            .map(|at| at.parse().expect("timestamp")),
                        requested_review_at: entry["requested_review_at"]
                            .as_str()
                            .map(|at| at.parse().expect("timestamp")),
                        requires_review: entry["requires_review"]
                            .as_bool()
                            .expect("requires_review"),
                    },
                ));
            assert_eq!(&rendered, entry, "preview card provider for {name}");
        }
    }

    let unreviewed = &body("admin_pcp_index")[0];
    assert!(unreviewed["id"].is_i64(), "the id is numeric, not a string");
    assert_eq!(unreviewed["trendable"], Value::Null);
    assert_eq!(unreviewed["requires_review"], Value::Bool(true));

    assert_eq!(body("admin_pcp_approve")["trendable"], Value::Bool(true));
    assert_eq!(body("admin_pcp_reject")["trendable"], Value::Bool(false));
    for name in ["admin_pcp_approve", "admin_pcp_reject"] {
        assert!(
            body(name)["reviewed_at"].is_string(),
            "{name} stamps reviewed_at"
        );
        assert_eq!(
            body(name)["requires_review"],
            Value::Bool(false),
            "{name} clears requires_review"
        );
    }

    let ids: Vec<i64> = body("admin_pcp_index")
        .as_array()
        .expect("array")
        .iter()
        .map(|entry| entry["id"].as_i64().expect("numeric"))
        .collect();
    let params = Params::from_query(None);
    let window = pagination::window(
        "http://www.example.com/api/v1/admin/trends/links/publishers",
        &params,
        &ids,
        preview_card_providers::LIMIT,
        true,
    );
    assert_eq!(
        pagination::link_header(window.next_path.as_deref(), window.prev_path.as_deref()),
        case("admin_pcp_index")["link"].as_str().map(str::to_owned)
    );
}

#[test]
fn the_v1_account_payloads_match_rails() {
    assert_eq!(
        body("v1_accounts_show_pending"),
        error_body(AppError::NotFound),
        "an unapproved local account is not found"
    );
    assert_eq!(
        body("v1_accounts_index").as_array().expect("array").len(),
        1,
        "index drops the unapproved account"
    );
    assert_eq!(
        body("v1_accounts_index")[0]["id"],
        body("v1_accounts_show")["id"]
    );

    assert_eq!(
        case("v1_accounts_follow_self")["status"].as_i64(),
        Some(403)
    );
    assert_eq!(
        body("v1_accounts_follow_self"),
        error_body(AppError::Forbidden(
            mastodon::app::controllers::controllers_i18n::t("en", "accounts.self_follow_error")
                .to_owned()
        ))
    );

    for name in [
        "v1_accounts_follow",
        "v1_accounts_mute",
        "v1_accounts_unmute",
        "v1_accounts_block",
        "v1_accounts_unblock",
        "v1_accounts_unfollow",
    ] {
        let relationship = body(name);
        assert!(
            relationship["id"].is_string(),
            "{name} renders a relationship"
        );
        assert!(relationship["following"].is_boolean());
        assert!(relationship["blocking"].is_boolean());
        assert!(relationship["muting"].is_boolean());
    }

    assert_eq!(
        body("v1_accounts_unfollow")["following"],
        body("v1_accounts_follow")["following"],
        "the relationship presenter reads its cache, so the flag does not change within the burst"
    );
}

#[test]
fn the_v1_account_create_token_response_matches_rails() {
    let created = body("v1_accounts_create");
    assert_eq!(
        created
            .as_object()
            .expect("object")
            .keys()
            .cloned()
            .collect::<Vec<_>>(),
        vec!["access_token", "token_type", "scope", "created_at"],
        "blank expires_in and refresh_token are rejected from the token response"
    );
    assert_eq!(created["token_type"], Value::String("Bearer".to_owned()));
    assert_eq!(created["scope"], Value::String("read write".to_owned()));
    assert!(
        created["created_at"].is_i64(),
        "created_at is a unix timestamp"
    );
    assert!(created["access_token"].as_str().expect("token").len() > 20);

    assert_eq!(
        case("v1_accounts_create_with_user_token")["status"].as_i64(),
        Some(403)
    );
    assert_eq!(
        body("v1_accounts_create_with_user_token"),
        error_body(AppError::Forbidden(
            "This method requires an client credentials authentication".to_owned()
        ))
    );

    assert_eq!(
        case("v1_accounts_create_invalid")["status"].as_i64(),
        Some(422)
    );
}
