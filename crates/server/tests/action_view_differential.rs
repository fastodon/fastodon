use mastodon::vendor::action_view::{
    content_tag, data_attributes, link_to, safe_join, tag, void, AttrValue, Content,
};
use serde_json::Value;

fn fixture() -> Value {
    let raw = include_str!("fixtures/action_view.json");
    serde_json::from_str(raw).expect("action_view.json")
}

fn attributes(options: &Value) -> Vec<(String, AttrValue)> {
    let mut out = Vec::new();
    for (key, value) in options.as_object().expect("options") {
        if key == "data" {
            let pairs: Vec<(&str, AttrValue)> = value
                .as_object()
                .expect("data")
                .iter()
                .map(|(inner, value)| (inner.as_str(), attr_value(value)))
                .collect();
            out.extend(data_attributes(&pairs));
            continue;
        }
        out.push((key.clone(), attr_value(value)));
    }
    out
}

fn attr_value(value: &Value) -> AttrValue {
    match value {
        Value::Null => AttrValue::Nil,
        Value::Bool(flag) => AttrValue::Boolean(*flag),
        Value::String(text) => AttrValue::Str(text.clone()),
        Value::Number(number) => AttrValue::Str(number.to_string()),
        Value::Array(items) => AttrValue::List(
            items
                .iter()
                .map(|item| item.as_str().unwrap_or_default().to_owned())
                .collect(),
        ),
        Value::Object(map) => AttrValue::Conditional(
            map.iter()
                .map(|(key, on)| (key.clone(), on.as_bool().unwrap_or(false)))
                .collect(),
        ),
    }
}

fn content(value: &Value) -> Option<Content> {
    value.as_str().map(Content::text)
}

#[test]
fn tag_builders_match_action_view() {
    let fixture = fixture();
    let rows = fixture["tag"].as_array().expect("tag");
    assert!(rows.len() >= 15);

    let mut saw_void = false;
    let mut saw_conditional_class = false;
    for row in rows {
        let name = row["name"].as_str().expect("name");
        let expected = row["value"].as_str().expect("no row should raise");
        let attributes = attributes(&row["options"]);
        let actual = if row["void"].as_bool().unwrap_or(false) {
            saw_void = true;
            void(name, &attributes)
        } else {
            tag(name, content(&row["content"]).as_ref(), &attributes)
        };
        assert_eq!(actual, expected, "tag.{name} {}", row["options"]);
        if row["options"].get("class").is_some_and(Value::is_object) {
            saw_conditional_class = true;
        }
    }
    assert!(saw_void, "no void element in the corpus");
    assert!(
        saw_conditional_class,
        "no conditional class hash in the corpus"
    );
}

#[test]
fn content_tag_matches_action_view() {
    for row in fixture()["content_tag"].as_array().expect("content_tag") {
        let name = row["name"].as_str().expect("name");
        assert_eq!(
            content_tag(
                name,
                content(&row["content"]).as_ref(),
                &attributes(&row["options"])
            ),
            row["value"].as_str().expect("value"),
            "content_tag {name}"
        );
    }
}

#[test]
fn link_to_matches_action_view() {
    let fixture = fixture();
    let rows = fixture["link_to"].as_array().expect("link_to");
    let mut saw_nil_name = false;
    for row in rows {
        let url = row["url"].as_str().expect("url");
        let name = content(&row["name"]);
        if name.is_none() {
            saw_nil_name = true;
        }
        assert_eq!(
            link_to(name.as_ref(), url, &attributes(&row["options"])),
            row["value"].as_str().expect("value"),
            "link_to {url}"
        );
    }
    assert!(saw_nil_name);
}

#[test]
fn safe_join_matches_action_view() {
    let fixture = fixture();
    let rows = fixture["safe_join"].as_array().expect("safe_join");
    let mut saw_safe_part = false;
    for row in rows {
        let parts: Vec<Content> = row["parts"]
            .as_array()
            .expect("parts")
            .iter()
            .map(|part| {
                let value = part["value"].as_str().unwrap_or_default();
                if part["html_safe"].as_bool().unwrap_or(false) {
                    saw_safe_part = true;
                    Content::safe(value)
                } else {
                    Content::text(value)
                }
            })
            .collect();
        assert_eq!(
            safe_join(&parts, row["separator"].as_str().unwrap_or_default()),
            row["value"].as_str().expect("value"),
        );
    }
    assert!(saw_safe_part, "no html_safe part in the corpus");
}

use mastodon::app::helpers::application_helper;

#[test]
fn the_application_helper_tag_builders_match_rails() {
    let fixture = fixture();

    let rows = fixture["opengraph"].as_array().expect("opengraph");
    assert!(!rows.is_empty());
    let mut saw_apostrophe = false;
    for row in rows {
        let property = row["property"].as_str().expect("property");
        let content = row["content"].as_str().expect("content");
        if content.contains('\'') {
            saw_apostrophe = true;
        }
        assert_eq!(
            application_helper::opengraph(property, content),
            row["value"].as_str().expect("value"),
            "opengraph {property}"
        );
    }
    assert!(saw_apostrophe, "no row exercises the `'` escape");

    for row in fixture["copyable_input"]
        .as_array()
        .expect("copyable_input")
    {
        let extras: Vec<(&str, &str)> = row["options"]
            .as_object()
            .expect("options")
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str().unwrap_or_default()))
            .collect();
        assert_eq!(
            application_helper::copyable_input(&extras),
            row["value"].as_str().expect("value"),
            "copyable_input {}",
            row["options"]
        );
    }

    let rows = fixture["custom_emoji_tag"]
        .as_array()
        .expect("custom_emoji_tag");
    let mut saw_both_branches = (false, false);
    for row in rows {
        let autoplay = row["autoplay"].as_bool().expect("autoplay");
        if autoplay {
            saw_both_branches.0 = true;
        } else {
            saw_both_branches.1 = true;
        }
        assert_eq!(
            application_helper::custom_emoji_tag(
                row["shortcode"].as_str().expect("shortcode"),
                row["url"].as_str().expect("url"),
                row["static_url"].as_str().expect("static_url"),
                row["url"].as_str().expect("url"),
                row["static_url"].as_str().expect("static_url"),
                autoplay,
            ),
            row["value"].as_str().expect("value"),
            "custom_emoji_tag autoplay={autoplay}"
        );
    }
    assert!(
        saw_both_branches.0 && saw_both_branches.1,
        "both autoplay branches must be exercised — their `alt` values differ"
    );
}
