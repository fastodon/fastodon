use mastodon::vendor::addressable_template::{expand, Error};
use serde_json::Value;

#[test]
fn expand_matches_addressable() {
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/addressable_template.json")).expect("fixture");
    let cases = fixture["cases"].as_array().expect("cases");
    assert!(cases.len() >= 60, "corpus is {} rows", cases.len());

    let mut divergences = Vec::new();
    for case in cases {
        let template = case["template"].as_str().expect("template");
        let url = case["url"].as_str().expect("url");
        let expected = match case["raise"].as_str() {
            None => Ok(case["value"].as_str().expect("value").to_owned()),
            Some("Addressable::Template::InvalidTemplateError") => Err("template"),
            Some("Addressable::Template::InvalidTemplateOperatorError") => Err("operator"),
            Some("Addressable::URI::InvalidURIError") => Err("uri"),
            Some(other) => panic!("{template:?}: unexpected {other}"),
        };
        let actual = expand(template, "url", url).map_err(|error| match error {
            Error::InvalidTemplate => "template",
            Error::InvalidTemplateOperator => "operator",
            Error::Uri(_) => "uri",
        });
        if actual != expected {
            divergences.push(format!(
                "expand({template:?}, url: {url:?}) => {actual:?} but Ruby says {expected:?}"
            ));
        }
    }

    assert!(
        divergences.is_empty(),
        "{} of {} cases diverge:\n{}",
        divergences.len(),
        cases.len(),
        divergences.join("\n")
    );
}
