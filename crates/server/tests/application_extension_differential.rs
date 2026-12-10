use mastodon::app::lib::application_extension::{
    confirmation_redirect_uri, redirect_uris, validate,
};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/application_extension.json")).expect("valid JSON")
}

#[test]
fn validations_match_the_real_concern() {
    let fixture = fixture();
    let cases = fixture["validations"].as_array().unwrap();
    assert_eq!(cases.len(), 6);

    for case in cases {
        let actual: Vec<[&str; 2]> = validate(
            case["name"].as_str().unwrap(),
            case["redirect_uri"].as_str().unwrap(),
            case["website"].as_str(),
        )
        .into_iter()
        .map(|error| [error.attribute(), error.kind()])
        .collect();
        let expected: Vec<[&str; 2]> = case["errors"]
            .as_array()
            .unwrap()
            .iter()
            .map(|pair| {
                let pair = pair.as_array().unwrap();
                [pair[0].as_str().unwrap(), pair[1].as_str().unwrap()]
            })
            .collect();
        assert_eq!(actual, expected, "{}", case["label"]);
    }
}

#[test]
fn accessors_match_ruby() {
    let fixture = fixture();
    let cases = fixture["cases"].as_array().unwrap();
    assert!(!cases.is_empty());
    for case in cases {
        let redirect_uri = case["redirect_uri"].as_str().unwrap();

        let want_conf = case["confirmation_redirect_uri"].as_str().unwrap();
        let expected_conf = if want_conf == "!ERROR:NoMethodError" {
            None
        } else {
            Some(want_conf.to_owned())
        };
        assert_eq!(
            confirmation_redirect_uri(redirect_uri),
            expected_conf,
            "confirmation_redirect_uri({redirect_uri:?})"
        );

        let want_uris: Vec<&str> = case["redirect_uris"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert_eq!(
            redirect_uris(redirect_uri),
            want_uris,
            "redirect_uris({redirect_uri:?})"
        );
    }
}
