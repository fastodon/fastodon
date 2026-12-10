use mastodon::config::rack_attack::{throttles, Identity};
use mastodon::vendor::action_controller::Parameters;

#[test]
fn every_rack_attack_discriminator_matches_ruby() {
    let fixture: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/rack_attack.json")).unwrap();
    for (name, case) in fixture.as_object().unwrap() {
        let input = &case["input"];
        let method = input["method"].as_str().unwrap().parse().unwrap();
        let path = input["path"].as_str().unwrap();
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        let body = input["email"]
            .as_str()
            .map(|email| format!("user[email]={email}"))
            .unwrap_or_default();
        let params =
            Parameters::from_body("application/x-www-form-urlencoded", body.as_bytes(), query)
                .unwrap();
        let optional_id = |key: &str| input[key].as_i64();
        let identity = Identity {
            user_id: optional_id("user_id"),
            token_id: optional_id("token_id"),
            warden_user_id: optional_id("warden_user_id"),
            attempt_user_id: optional_id("attempt_user_id"),
        };
        let actual = throttles(
            &method,
            path,
            input["ip"].as_str().unwrap().parse().unwrap(),
            &params,
            &identity,
        )
        .into_iter()
        .map(|item| {
            serde_json::json!({
                "name": item.name,
                "discriminator": item.discriminator,
                "limit": item.limit,
                "period": item.period,
            })
        })
        .collect::<Vec<_>>();
        assert_eq!(serde_json::Value::Array(actual), case["matches"], "{name}");
    }
}
