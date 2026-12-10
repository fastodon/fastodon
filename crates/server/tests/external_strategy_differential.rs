use std::path::Path;

use mastodon::models::user_auth::external_strategy_valid_params;

#[test]
fn ldap_strategy_parameter_gate_matches_ruby() {
    let fixture: serde_json::Value = serde_json::from_slice(
        &std::fs::read(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/external_strategy.json"),
        )
        .unwrap(),
    )
    .unwrap();
    for (password, expected) in fixture.as_object().unwrap() {
        let password = if password == "nil" { "" } else { password };
        assert_eq!(
            external_strategy_valid_params(password),
            expected["ldap"].as_bool().unwrap()
        );
    }
}
