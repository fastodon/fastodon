use std::collections::BTreeSet;

use mastodon::config::routes::{escape_segment, Routes};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/routing.json")).expect("valid JSON")
}

fn routes(fixture: &Value) -> Routes {
    Routes::new(
        fixture["web_domain"].as_str().expect("web_domain"),
        fixture["use_https"].as_bool().expect("use_https"),
    )
}

fn expected(row: &Value) -> Option<&str> {
    match row.get("crash") {
        Some(class) => {
            assert_eq!(
                class.as_str(),
                Some("ActionController::UrlGenerationError"),
                "only a route-constraint failure may be recorded as a crash"
            );
            None
        }
        None => Some(row["url"].as_str().expect("url")),
    }
}

fn arg_str<'a>(row: &'a Value, key: &str) -> &'a str {
    row["args"][key].as_str().unwrap_or_else(|| {
        panic!("row {row} has no string arg {key}");
    })
}

fn arg_i64(row: &Value, key: &str) -> i64 {
    row["args"][key]
        .as_i64()
        .unwrap_or_else(|| panic!("row {row} has no integer arg {key}"))
}

#[test]
fn matches_rails() {
    let fixture = fixture();
    let routes = routes(&fixture);
    let helpers = fixture["helpers"].as_object().expect("helpers object");
    let mut read: BTreeSet<&str> = BTreeSet::new();

    let mut check = |name: &'static str, f: &dyn Fn(&Value) -> Option<String>| {
        let rows = helpers
            .get(name)
            .unwrap_or_else(|| panic!("fixture has no rows for {name}"))
            .as_array()
            .expect("rows array");
        assert!(!rows.is_empty(), "{name} has no rows");
        for row in rows {
            assert_eq!(
                f(row).as_deref(),
                expected(row),
                "{name} for {}",
                row["args"]
            );
        }
        read.insert(name);
    };

    check("account_url", &|r| {
        Some(routes.account_url(arg_str(r, "username")))
    });
    check("account_followers_url", &|r| {
        Some(routes.account_followers_url(arg_str(r, "username")))
    });
    check("account_following_index_url", &|r| {
        Some(routes.account_following_index_url(arg_str(r, "username")))
    });
    check("account_inbox_url", &|r| {
        Some(routes.account_inbox_url(arg_str(r, "username")))
    });
    check("account_outbox_url", &|r| {
        Some(routes.account_outbox_url(arg_str(r, "username")))
    });
    check("account_actor_collection_url", &|r| {
        routes.account_actor_collection_url(arg_str(r, "username"), arg_str(r, "collection"))
    });
    check("account_quote_authorization_url", &|r| {
        Some(routes.account_quote_authorization_url(arg_str(r, "username"), arg_i64(r, "id")))
    });

    check("account_status_url", &|r| {
        Some(routes.account_status_url(arg_str(r, "username"), arg_i64(r, "id")))
    });
    check("activity_account_status_url", &|r| {
        Some(routes.activity_account_status_url(arg_str(r, "username"), arg_i64(r, "id")))
    });
    check("account_status_replies_url", &|r| {
        Some(routes.account_status_replies_url(arg_str(r, "username"), arg_i64(r, "id")))
    });
    check("account_status_likes_url", &|r| {
        Some(routes.account_status_likes_url(arg_str(r, "username"), arg_i64(r, "id")))
    });
    check("account_status_shares_url", &|r| {
        Some(routes.account_status_shares_url(arg_str(r, "username"), arg_i64(r, "id")))
    });

    check("ap_account_url", &|r| {
        Some(routes.ap_account_url(arg_i64(r, "id")))
    });
    check("ap_account_inbox_url", &|r| {
        Some(routes.ap_account_inbox_url(arg_i64(r, "id")))
    });
    check("ap_account_outbox_url", &|r| {
        Some(routes.ap_account_outbox_url(arg_i64(r, "id")))
    });
    check("ap_account_followers_url", &|r| {
        Some(routes.ap_account_followers_url(arg_i64(r, "id")))
    });
    check("ap_account_following_index_url", &|r| {
        Some(routes.ap_account_following_index_url(arg_i64(r, "id")))
    });
    check("ap_account_featured_collections_url", &|r| {
        Some(routes.ap_account_featured_collections_url(arg_i64(r, "id")))
    });
    check("ap_account_actor_collection_url", &|r| {
        routes.ap_account_actor_collection_url(arg_i64(r, "id"), arg_str(r, "collection"))
    });
    check("ap_account_collection_url", &|r| {
        Some(routes.ap_account_collection_url(arg_i64(r, "account_id"), arg_i64(r, "id")))
    });
    check("ap_account_collection_item_url", &|r| {
        Some(routes.ap_account_collection_item_url(arg_i64(r, "account_id"), arg_i64(r, "id")))
    });
    check("ap_account_feature_authorization_url", &|r| {
        Some(
            routes.ap_account_feature_authorization_url(arg_i64(r, "account_id"), arg_i64(r, "id")),
        )
    });
    check("ap_account_quote_authorization_url", &|r| {
        Some(routes.ap_account_quote_authorization_url(arg_i64(r, "account_id"), arg_i64(r, "id")))
    });
    check("ap_account_status_url", &|r| {
        Some(routes.ap_account_status_url(arg_i64(r, "account_id"), arg_i64(r, "id")))
    });
    check("activity_ap_account_status_url", &|r| {
        Some(routes.activity_ap_account_status_url(arg_i64(r, "account_id"), arg_i64(r, "id")))
    });
    check("ap_account_status_replies_url", &|r| {
        Some(routes.ap_account_status_replies_url(arg_i64(r, "account_id"), arg_i64(r, "id")))
    });
    check("ap_account_status_likes_url", &|r| {
        Some(routes.ap_account_status_likes_url(arg_i64(r, "account_id"), arg_i64(r, "id")))
    });
    check("ap_account_status_shares_url", &|r| {
        Some(routes.ap_account_status_shares_url(arg_i64(r, "account_id"), arg_i64(r, "id")))
    });

    check("short_account_url", &|r| {
        routes.short_account_url(arg_str(r, "username"))
    });
    check("account_with_domain_url", &|r| {
        routes.account_with_domain_url(arg_str(r, "username"))
    });
    check("short_account_tag_url", &|r| {
        routes.short_account_tag_url(arg_str(r, "username"), arg_str(r, "tag"))
    });
    check("short_account_status_url", &|r| {
        routes.short_account_status_url(arg_str(r, "username"), arg_i64(r, "id"))
    });
    check("embed_short_account_status_url", &|r| {
        routes.embed_short_account_status_url(arg_str(r, "username"), arg_i64(r, "id"))
    });
    check("public_wrapstodon_url", &|r| {
        routes.public_wrapstodon_url(
            arg_str(r, "username"),
            r["args"]["year"].as_i64().expect("year") as i32,
            arg_str(r, "share_key"),
        )
    });

    check("tag_url", &|r| Some(routes.tag_url(arg_str(r, "name"))));
    check("emoji_url", &|r| Some(routes.emoji_url(arg_i64(r, "id"))));
    check("collection_url", &|r| {
        Some(routes.collection_url(arg_i64(r, "id")))
    });
    check("context_url", &|r| routes.context_url(arg_str(r, "id")));
    check("items_context_url", &|r| {
        routes.items_context_url(arg_str(r, "id"))
    });
    check("media_proxy_url", &|r| {
        Some(routes.media_proxy_url(arg_i64(r, "id")))
    });

    check("root_url", &|_| Some(routes.root_url()));
    check("about_url", &|_| Some(routes.about_url()));
    check("about_more_url", &|_| {
        Some(routes.about_more_url_instance_actor())
    });
    check("instance_actor_url", &|_| Some(routes.instance_actor_url()));
    check("instance_actor_inbox_url", &|_| {
        Some(routes.instance_actor_inbox_url())
    });
    check("instance_actor_outbox_url", &|_| {
        Some(routes.instance_actor_outbox_url())
    });
    check("inbox_url", &|_| Some(routes.inbox_url()));
    check("privacy_policy_url", &|_| Some(routes.privacy_policy_url()));
    check("terms_of_service_url", &|_| {
        Some(routes.terms_of_service_url())
    });
    check("webfinger_url", &|_| Some(routes.webfinger_url()));
    check("host_meta_url", &|_| Some(routes.host_meta_url()));
    check("nodeinfo_url", &|_| Some(routes.nodeinfo_url()));
    check("nodeinfo_schema_url", &|_| {
        Some(routes.nodeinfo_schema_url())
    });
    check("share_url", &|_| Some(routes.share_url()));

    check("redirect_account_path", &|r| {
        Some(routes.redirect_account_path(arg_i64(r, "id")))
    });
    check("redirect_status_path", &|r| {
        Some(routes.redirect_status_path(arg_i64(r, "id")))
    });
    check("redirect_collection_path", &|r| {
        Some(routes.redirect_collection_path(arg_i64(r, "id")))
    });

    let present: BTreeSet<&str> = helpers.keys().map(String::as_str).collect();
    let unread: Vec<&&str> = present.difference(&read).collect();
    assert!(unread.is_empty(), "fixture rows nothing reads: {unread:?}");
}

#[test]
fn the_segment_escape_set_matches_the_sweep() {
    let fixture = fixture();
    let sweep = fixture["segment_escape"]
        .as_object()
        .expect("segment_escape object");
    assert!(sweep.len() > 0x80, "the sweep must cover all of ASCII");

    for (code_point, expected) in sweep {
        let code = u32::from_str_radix(code_point.trim_start_matches("U+"), 16).expect("U+XXXX");
        let ch = char::from_u32(code).expect("valid codepoint");
        assert_eq!(
            escape_segment(&ch.to_string()),
            expected.as_str().expect("escaped form"),
            "escaping {code_point}"
        );
    }
}
