use mastodon::models::user::{normalize_chosen_languages, normalize_locale, normalize_time_zone};
use mastodon::models::user_auth::{email_present, valid_omniauth_username};
use serde_json::Value;

#[test]
fn user_normalizers_and_omniauth_helpers_match_rails() {
    let fixture: Value = serde_json::from_str(include_str!("fixtures/user.json")).unwrap();

    for row in fixture["locale"].as_array().unwrap() {
        let input = row[0].as_str();
        assert_eq!(
            normalize_locale(input),
            row[1].as_str().map(str::to_owned),
            "locale {input:?}"
        );
    }
    for row in fixture["time_zone"].as_array().unwrap() {
        let input = row[0].as_str();
        assert_eq!(
            normalize_time_zone(input),
            row[1].as_str().map(str::to_owned),
            "time zone {input:?}"
        );
    }
    for row in fixture["chosen_languages"].as_array().unwrap() {
        let input = if row[0].is_null() {
            Vec::new()
        } else {
            row[0]
                .as_array()
                .unwrap()
                .iter()
                .map(|value| value.as_str().map(str::to_owned))
                .collect()
        };
        let expected = row[1].as_array().map(|values| {
            values
                .iter()
                .map(|value| value.as_str().unwrap().to_owned())
                .collect()
        });
        assert_eq!(normalize_chosen_languages(input), expected);
    }
    for row in fixture["omniauth_username"].as_array().unwrap() {
        assert_eq!(
            valid_omniauth_username(row[0].as_str().unwrap()),
            row[1].as_str().unwrap()
        );
    }
    for row in fixture["email_present"].as_array().unwrap() {
        assert_eq!(email_present(row[0].as_str()), row[1].as_bool());
    }
}
