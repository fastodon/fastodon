use mastodon::models::account::{
    feature_policy_as_keys, feature_policy_for_account, featureable_by, FeatureRelationship,
    FeatureSettings, PolicyKind,
};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/feature_policy.json")).expect("valid JSON")
}

#[test]
fn matches_ruby() {
    let fixture = fixture();
    let cases = fixture["cases"].as_array().unwrap();
    assert!(cases.len() > 800, "corpus should be exhaustive");

    for (i, case) in cases.iter().enumerate() {
        let local = case["local"].as_bool().unwrap();
        let discoverable = case["discoverable"].as_bool().unwrap();
        let locked = case["locked"].as_bool().unwrap();
        let bitmap = case["bitmap"].as_i64().unwrap();
        let is_self = case["is_self"].as_bool().unwrap();
        let other_nil = case["other_nil"].as_bool().unwrap();
        let ofs = case["other_follows_self"].as_bool().unwrap();
        let sfo = case["self_follows_other"].as_bool().unwrap();

        let settings = FeatureSettings {
            is_local: local,
            discoverable,
            locked,
            feature_approval_policy: bitmap,
        };
        let other = (!other_nil).then_some(FeatureRelationship {
            is_self,
            other_follows_self: ofs,
            self_follows_other: sfo,
        });

        let policy = feature_policy_for_account(settings, other);
        assert_eq!(
            policy.name(),
            case["feature_policy_for_account"].as_str().unwrap(),
            "case {i}: feature_policy_for_account ({})",
            case["bitmap_name"]
        );

        let expect_keys = |node: &Value| -> Vec<String> {
            node.as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap().to_string())
                .collect()
        };
        let auto_keys: Vec<String> = feature_policy_as_keys(PolicyKind::Automatic, settings)
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(
            auto_keys,
            expect_keys(&case["as_keys_automatic"]),
            "case {i}: as_keys(:automatic)"
        );
        let man_keys: Vec<String> = feature_policy_as_keys(PolicyKind::Manual, settings)
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(
            man_keys,
            expect_keys(&case["as_keys_manual"]),
            "case {i}: as_keys(:manual)"
        );

        if let Some(expected) = case["featureable_by"].as_bool() {
            let actual = featureable_by(settings, other);
            assert_eq!(actual, expected, "case {i}: featureable_by?");
        }
    }
}
