use mastodon::app::helpers::authorized_fetch::{
    actors_require_signature, authorized_fetch_mode, authorized_fetch_overridden, Mode,
};
use mastodon::vendor::psych::Value as YamlValue;
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/authorized_fetch.json")).expect("valid JSON")
}

#[test]
fn matches_ruby() {
    let fixture = fixture();
    let cases = fixture["cases"].as_array().unwrap();
    assert!(!cases.is_empty());
    for case in cases {
        let env = case["env"].as_str();
        let setting = match &case["setting"] {
            Value::Null => YamlValue::Null,
            Value::Bool(flag) => YamlValue::Bool(*flag),
            Value::String(text) => YamlValue::Str(text.clone()),
            other => panic!("unexpected setting {other}"),
        };
        let limited = case["limited_federation_mode"].as_bool().unwrap();
        let mode = Mode::resolve(env, &setting);
        let label = format!("env={env:?} setting={setting:?} limited={limited}");

        assert_eq!(mode.as_str(), case["authorized_fetch_mode"], "{label}");
        assert_eq!(
            authorized_fetch_mode(mode, limited),
            case["authorized_fetch_mode?"].as_bool().unwrap(),
            "{label}"
        );
        assert_eq!(
            actors_require_signature(mode, limited),
            case["actors_require_signature?"].as_bool().unwrap(),
            "{label}"
        );
        assert_eq!(
            authorized_fetch_overridden(env.is_some(), limited),
            case["authorized_fetch_overridden?"].as_bool().unwrap(),
            "{label}"
        );
    }
}
