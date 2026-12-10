use mastodon::app::helpers::filters_helper::{filter_action_label, filter_keywords, Translation};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/filters_helper.json")).expect("valid JSON")
}

#[test]
fn matches_ruby() {
    let fixture = fixture();
    let cases = fixture["keywords"].as_array().unwrap();
    assert!(!cases.is_empty());
    for case in cases {
        let keywords: Vec<&str> = case["keywords"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert_eq!(
            filter_keywords(&keywords),
            case["result"].as_str().unwrap(),
            "filter_keywords({keywords:?})"
        );
    }
}

#[test]
fn action_labels_match_the_real_view_helper() {
    let fixture = fixture();
    let cases = fixture["actions"].as_array().unwrap();
    assert!(!cases.is_empty());
    for case in cases {
        let translation = |key: &str| Translation {
            text: case[key]["text"].as_str().unwrap(),
            html_safe: case[key]["html_safe"].as_bool().unwrap(),
        };
        assert_eq!(
            filter_action_label(translation("label"), translation("hint")),
            case["result"].as_str().unwrap(),
            "filter_action_label({:?})",
            case["action"]
        );
    }
}
