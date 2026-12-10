use std::collections::BTreeMap;

use mastodon::config::env::RailsEnv;
use mastodon::config::hosts::Hosts;
use mastodon::config::mastodon::MastodonConfig;
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/rails_config.json")).expect("valid JSON")
}

fn env_of(case: &Value) -> BTreeMap<String, String> {
    case["env"]
        .as_object()
        .expect("env object")
        .iter()
        .map(|(k, v)| (k.clone(), v.as_str().expect("string env value").to_owned()))
        .collect()
}

fn rails_env(fixture: &Value) -> RailsEnv {
    match fixture["rails_env"].as_str().expect("rails_env") {
        "test" => RailsEnv::Test,
        "production" => RailsEnv::Production,
        other => panic!("unexpected Rails env {other}"),
    }
}

fn as_optional_string(entry: &Value) -> Option<String> {
    match &entry["value"] {
        Value::Null => None,
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        other => panic!("unexpected scalar {other}"),
    }
}

#[test]
fn mastodon_config_matches_ruby() {
    let fixture = fixture();
    let rails_env = rails_env(&fixture);
    let cases = fixture["mastodon"].as_array().expect("mastodon cases");
    assert!(!cases.is_empty());

    let mut crashes = 0;
    for case in cases {
        let env = env_of(case);

        if let Some(class) = case["crash"].as_str() {
            assert_eq!(class, "RuntimeError");
            let resolved = MastodonConfig::resolve(&env, rails_env);
            let raw = env
                .get("EXPERIMENTAL_FEATURES")
                .expect("crash case sets it");
            assert_eq!(
                resolved.experimental_features.as_deref(),
                Some(format!("{raw},testing_only").as_str())
            );
            crashes += 1;
            continue;
        }

        let got = MastodonConfig::resolve(&env, rails_env);

        assert_eq!(
            got.experimental_features,
            as_optional_string(&case["experimental_features"]),
            "experimental_features for {env:?}"
        );
        assert_eq!(
            got.limited_federation_mode,
            case["limited_federation_mode"]["value"]
                .as_bool()
                .expect("boolean"),
            "limited_federation_mode for {env:?}"
        );
        assert_eq!(
            got.self_destruct_value,
            as_optional_string(&case["self_destruct_value"]),
            "self_destruct_value for {env:?}"
        );
        // Deviation: without UPDATE_CHECK_URL upstream checks api.joinmastodon.org; Fastodon
        // checks api.fastodon.org.
        let expected_update_url = if env.contains_key("UPDATE_CHECK_URL") {
            as_optional_string(&case["software_update_url"])
        } else {
            assert_eq!(
                as_optional_string(&case["software_update_url"]).as_deref(),
                Some("https://api.joinmastodon.org/update-check"),
                "upstream default for {env:?}"
            );
            Some("https://api.fastodon.org/update-check".to_owned())
        };
        assert_eq!(
            Some(got.software_update_url.clone()),
            expected_update_url,
            "software_update_url for {env:?}"
        );
        assert_eq!(
            got.donation_campaigns.api_url,
            as_optional_string(&case["donation_campaigns_api_url"]),
            "donation_campaigns.api_url for {env:?}"
        );
        assert_eq!(
            got.donation_campaigns.environment,
            as_optional_string(&case["donation_campaigns_environment"]),
            "donation_campaigns.environment for {env:?}"
        );
        assert_eq!(
            got.source.base_url,
            as_optional_string(&case["source_base_url"]),
            "source.base_url for {env:?}"
        );
        assert_eq!(
            got.source.tag,
            as_optional_string(&case["source_tag"]),
            "source.tag for {env:?}"
        );
        assert_eq!(
            got.version.metadata,
            as_optional_string(&case["version_metadata"]),
            "version.metadata for {env:?}"
        );
        assert_eq!(
            got.version.prerelease,
            as_optional_string(&case["version_prerelease"]),
            "version.prerelease for {env:?}"
        );

        match as_optional_string(&case["source_repository"]) {
            Some(repository) => assert_eq!(got.source.repository, repository),
            None => assert_eq!(
                got.source.repository, "",
                "only a set-but-empty GITHUB_REPOSITORY may read as nil"
            ),
        }
    }
    assert_eq!(crashes, 2, "both YAML-breaking values must be exercised");
}

#[test]
fn source_tag_retyping_is_confined_to_the_rendering() {
    let fixture = fixture();
    let case = fixture["mastodon"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["env"]["SOURCE_TAG"] == "123")
        .expect("the numeric SOURCE_TAG case");
    assert_eq!(case["source_tag"]["class"], "Integer");
    assert_eq!(case["source_tag"]["value"], Value::from(123));

    let got = MastodonConfig::resolve(&env_of(case), rails_env(&fixture));
    assert_eq!(got.source.tag.as_deref(), Some("123"));
}

#[test]
fn hosts_match_ruby() {
    let fixture = fixture();
    let rails_env = rails_env(&fixture);
    let cases = fixture["hosts"].as_array().expect("hosts cases");
    assert!(!cases.is_empty());

    for case in cases {
        let env = env_of(case);
        let got = Hosts::resolve(&env, rails_env);

        assert_eq!(
            got.local_domain,
            case["local_domain"].as_str().unwrap(),
            "local_domain for {env:?}"
        );
        assert_eq!(
            got.web_domain,
            case["web_domain"].as_str().unwrap(),
            "web_domain for {env:?}"
        );
        assert_eq!(
            got.use_https,
            case["use_https"].as_bool().unwrap(),
            "use_https for {env:?}"
        );
        assert_eq!(
            got.use_s3,
            case["use_s3"].as_bool().unwrap(),
            "use_s3 for {env:?}"
        );
        assert_eq!(
            got.use_swift,
            case["use_swift"].as_bool().unwrap(),
            "use_swift for {env:?}"
        );
        let expected_alternates: Vec<&str> = case["alternate_domains"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert_eq!(
            got.alternate_domains, expected_alternates,
            "alternate_domains for {env:?}"
        );
        assert_eq!(
            got.streaming_api_base_url,
            case["streaming_api_base_url"].as_str().unwrap(),
            "streaming_api_base_url for {env:?}"
        );
    }
}
