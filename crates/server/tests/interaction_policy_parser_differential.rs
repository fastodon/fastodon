use mastodon::app::lib::interaction_policy::{parse_bitmap, AccountUris};
use serde_json::Value;

const FOLLOWERS: &str = "https://ex.test/users/a/followers";
const FOLLOWING: &str = "https://ex.test/users/a/following";
const ACTOR: &str = "https://ex.test/users/a";

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/interaction_policy_parser.json"))
        .expect("valid JSON")
}

#[test]
fn matches_ruby() {
    let account = AccountUris {
        followers_url: FOLLOWERS,
        following_url: FOLLOWING,
        actor_uri: ACTOR,
    };

    let fixture = fixture();
    let cases = fixture["cases"].as_array().unwrap();
    assert!(cases.len() > 20);

    let mut saw_crash = false;
    let mut saw_nonzero_divergence = false;

    for (i, case) in cases.iter().enumerate() {
        let wrapper: Value = serde_json::from_str(case["json"].as_str().unwrap()).unwrap();
        let value = &wrapper["v"];
        let port = parse_bitmap(Some(value), &account);
        let kind = case["kind"].as_str().unwrap();
        let upstream = &case["upstream"];

        match kind {
            "parity" => {
                let bitmap = upstream["bitmap"]
                    .as_i64()
                    .unwrap_or_else(|| panic!("case {i}: parity case must have a bitmap"));
                assert_eq!(port, bitmap, "case {i}: bitmap ({})", case["json"]);
            }
            "fixed" => {
                assert_eq!(port, 0, "case {i}: fixed case must be 0 ({})", case["json"]);
                if upstream.get("crash").is_some() {
                    saw_crash = true;
                } else if upstream["bitmap"].as_i64() != Some(0) {
                    saw_nonzero_divergence = true;
                }
            }
            other => panic!("case {i}: unknown kind {other}"),
        }
    }

    assert!(
        saw_crash,
        "corpus must exercise the upstream TypeError crash"
    );
    assert!(
        saw_nonzero_divergence,
        "corpus must exercise the upstream substring-match divergence"
    );
}
