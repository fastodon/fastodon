use std::collections::BTreeMap;

use mastodon::app::helpers::accounts_helper::{
    account_description, account_formatted_stat, acct, display_name, AccountLabels,
};
use mastodon::vendor::number_helper::HumanOptions;
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/accounts_helper.json")).expect("valid JSON")
}

fn options(value: &Value) -> HumanOptions {
    HumanOptions {
        precision: value["precision"].as_i64().unwrap(),
        significant: value["significant"].as_bool().unwrap(),
        strip_insignificant_zeros: value["strip_insignificant_zeros"].as_bool().unwrap(),
        format: value["format"].as_str().unwrap().to_owned(),
        separator: value["separator"].as_str().unwrap().to_owned(),
        delimiter: value["delimiter"].as_str().unwrap().to_owned(),
        units: value["units"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(key, value)| (key.parse().unwrap(), value.as_str().unwrap().to_owned()))
            .collect::<BTreeMap<_, _>>(),
        plural_units: BTreeMap::new(),
        plural_rule: mastodon::vendor::number_helper::PluralRule::Other,
    }
}

#[test]
fn display_name_matches_rails() {
    for case in fixture()["display_name"].as_array().unwrap() {
        let custom = case["custom_emojify"].as_bool().unwrap();
        let renderer_input = case["renderer_input"].as_str();
        let output = display_name(
            case["display_name"].as_str(),
            case["username"].as_str().unwrap(),
            custom,
            |input| {
                assert_eq!(Some(input), renderer_input);
                assert_eq!(
                    case["renderer_input_html_safe"].as_bool(),
                    Some(true),
                    "h(str) must be a SafeBuffer"
                );
                format!("rendered({input})")
            },
        );
        assert_eq!(output.text, case["output"].as_str().unwrap(), "case={case}");
        assert_eq!(
            output.html_safe,
            case["output_html_safe"].as_bool().unwrap(),
            "case={case}"
        );
    }
}

#[test]
fn acct_matches_rails() {
    for case in fixture()["acct"].as_array().unwrap() {
        assert_eq!(
            acct(
                case["local"].as_bool().unwrap(),
                case["acct"].as_str().unwrap(),
                case["pretty_acct"].as_str().unwrap(),
                case["hostname"].as_str().unwrap(),
            ),
            case["output"].as_str().unwrap(),
            "case={case}"
        );
    }
}

#[test]
fn formatted_stat_and_description_match_rails() {
    let fixture = fixture();
    let options = options(&fixture["human_options"]);

    for case in fixture["formatted_stat"].as_array().unwrap() {
        assert_eq!(
            account_formatted_stat(case["value"].as_i64().unwrap(), &options),
            case["output"].as_str().unwrap(),
            "case={case}"
        );
    }

    for case in fixture["description"].as_array().unwrap() {
        assert_eq!(
            account_description(
                case["statuses"].as_i64().unwrap(),
                case["following"].as_i64().unwrap(),
                case["followers"].as_i64().unwrap(),
                case["note"].as_str().unwrap(),
                AccountLabels {
                    posts: case["posts_label"].as_str().unwrap(),
                    following: case["following_label"].as_str().unwrap(),
                    followers: case["followers_label"].as_str().unwrap(),
                },
                &options,
            ),
            case["output"].as_str().unwrap(),
            "case={case}"
        );
    }
}
