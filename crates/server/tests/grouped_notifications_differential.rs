use mastodon::app::presenters::grouped_notifications_presenter::{Group, Presenter};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/grouped_notifications.json")).expect("valid JSON")
}

fn i64_vec(v: &Value) -> Vec<i64> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_i64().unwrap())
        .collect()
}

#[test]
fn presenter_matches_ruby() {
    let fixture = fixture();
    let scenarios = fixture["scenarios"].as_array().unwrap();
    assert!(scenarios.len() >= 9);

    let mut saw_fix = false;

    for scenario in scenarios {
        let name = scenario["name"].as_str().unwrap();
        let groups: Vec<Group> = scenario["groups"]
            .as_array()
            .unwrap()
            .iter()
            .map(|g| Group {
                target_status: if g["target_status"].is_null() {
                    None
                } else {
                    Some(g["target_status"].as_i64().unwrap())
                },
                sample_accounts: i64_vec(&g["sample_accounts"]),
            })
            .collect();
        let expand = scenario["options"]["expand_accounts"].as_str();
        let expected = &scenario["expected"];
        let presenter = Presenter::new(&groups, expand);

        if scenario["upstream_raises"].as_bool().unwrap_or(false) {
            saw_fix = true;
        }

        assert_eq!(
            presenter.notification_groups(),
            groups,
            "{name}: notification_groups"
        );
        assert_eq!(
            presenter.statuses(),
            i64_vec(&expected["statuses"]),
            "{name}: statuses"
        );
        assert_eq!(
            presenter.accounts(),
            i64_vec(&expected["accounts"]),
            "{name}: accounts"
        );
        assert_eq!(
            presenter.partial_accounts(),
            i64_vec(&expected["partial_accounts"]),
            "{name}: partial_accounts"
        );
    }

    assert!(saw_fix, "the latent-crash fix scenario must be present");
}
