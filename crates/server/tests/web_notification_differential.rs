use mastodon::app::serializers::web_notification::{self, Notification};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/web_notification.json")).unwrap()
}

#[test]
fn web_notification_serializer_matches_rails() {
    let fixture = fixture();
    let cases = fixture["cases"].as_array().unwrap();
    assert!(cases.len() >= 8);

    for case in cases {
        let input = &case["input"];
        let string = |key: &str| input[key].as_str().unwrap_or("");
        let actual = web_notification::serialize(&Notification {
            access_token: "ACCESS_TOKEN",
            preferred_locale: Some("en"),
            notification_id: case["output"]["notification_id"].as_i64().unwrap(),
            notification_type: string("type"),
            icon: "https://cdn.example/avatar.png",
            from_display_name: string("display_name"),
            from_username: string("username"),
            from_note: string("note"),
            target_spoiler_text: input.get("spoiler").and_then(Value::as_str),
            target_text: if input["no_status"].as_bool() == Some(true) {
                None
            } else {
                input.get("text").and_then(Value::as_str)
            },
        });
        assert_eq!(actual, case["output"], "{}", case["name"]);
    }
}
