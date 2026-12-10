use mastodon::app::services::fetch_oembed_service::{self as oembed, Format};
use mastodon::vendor::ox_load;
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/fetch_oembed_xml.json")).expect("fixture")
}

const DECLARED_DEVIATIONS: [&str; 2] = ["text_root", "mixed"];

#[test]
fn the_constants_match() {
    assert_eq!(
        fixture()["expires_in_seconds"].as_i64(),
        Some(oembed::ENDPOINT_CACHE_EXPIRES_IN_SECONDS)
    );
}

#[test]
fn ox_load_and_the_xml_branch_match_the_real_service() {
    let fixture = fixture();
    let rows = fixture["xml"].as_array().expect("xml");
    assert!(rows.len() >= 20, "corpus is {} rows", rows.len());

    let mut parsed_ok = 0usize;
    let mut parse_errors = 0usize;
    let mut deviations = 0usize;

    for row in rows {
        let name = row["name"].as_str().unwrap();
        let body = row["body"].as_str().unwrap();

        let loaded = ox_load::load_hash_no_attrs(body);
        match row["ox_load"].get("value") {
            Some(expected) => assert_eq!(
                loaded
                    .as_ref()
                    .map(|value| value.clone().unwrap_or(Value::Null)),
                Ok(expected.clone()),
                "{name}: Ox.load"
            ),
            None => assert!(loaded.is_err(), "{name}: Ox.load should raise"),
        }

        let actual = oembed::parse_for_format(body, Format::Xml);
        match row["parsed"].get("value") {
            Some(expected) => {
                parsed_ok += 1;
                assert_eq!(
                    actual
                        .as_ref()
                        .map(|value| value.clone().unwrap_or(Value::Null)),
                    Ok(expected.clone()),
                    "{name}: parse_for_format"
                );
            }
            None => {
                parse_errors += 1;
                assert!(actual.is_err(), "{name}: parse_for_format should raise");
            }
        }

        let Ok(Some(parsed)) = &actual else { continue };
        let kept = oembed::is_valid(parsed);
        let validated = &row["validated"];
        if DECLARED_DEVIATIONS.contains(&name) {
            deviations += 1;
            assert_eq!(
                validated["raise"].as_str(),
                Some("TypeError"),
                "{name}: upstream no longer crashes -- revisit CLAUDE.md D48"
            );
            assert!(
                !kept,
                "{name}: the port must reject it, not crash or accept"
            );
            continue;
        }
        let expected_kept = validated.get("value").is_some_and(|value| !value.is_null());
        assert_eq!(kept, expected_kept, "{name}: validate");
    }

    assert!(parsed_ok >= 15, "only {parsed_ok} bodies parsed");
    assert!(
        parse_errors >= 3,
        "only {parse_errors} bodies were rejected"
    );
    assert_eq!(deviations, DECLARED_DEVIATIONS.len());
}

#[test]
fn the_json_branch_matches() {
    for row in fixture()["json"].as_array().expect("json") {
        let body = row["body"].as_str().unwrap();
        let actual = oembed::parse_for_format(body, Format::Json);
        match (row["parsed"].get("value"), row["parsed"]["raise"].as_str()) {
            (Some(expected), _) => assert_eq!(
                actual
                    .as_ref()
                    .map(|value| value.clone().unwrap_or(Value::Null)),
                Ok(expected.clone()),
                "parse_for_format({body:?})"
            ),
            (None, Some("NoMethodError")) => {
                let parsed = actual
                    .as_ref()
                    .expect("the port parses it")
                    .clone()
                    .expect("a value");
                assert!(
                    !oembed::is_valid(&parsed),
                    "{body:?}: upstream crashed; the port must reject, not accept"
                );
                continue;
            }
            (None, _) => assert!(actual.is_err(), "{body:?} should raise"),
        }
        if let Ok(Some(parsed)) = &actual {
            let expected_kept = row["validated"]
                .get("value")
                .is_some_and(|value| !value.is_null());
            assert_eq!(
                oembed::is_valid(parsed),
                expected_kept,
                "validate({body:?})"
            );
        }
    }
}

#[test]
fn the_endpoint_cache_decision_matches() {
    let mut cached = 0usize;
    let mut skipped = 0usize;
    for row in fixture()["cache"].as_array().expect("cache") {
        let endpoint = row["endpoint"].as_str().unwrap();
        let url = row["url"].as_str().unwrap();
        let matches = row["matches"].as_bool().unwrap();
        let template = oembed::endpoint_template(endpoint);

        assert_eq!(
            template.is_some(),
            matches,
            "URL_REGEX match for {endpoint:?}"
        );
        if matches {
            cached += 1;
            assert_eq!(
                template.as_deref(),
                row["template"].as_str(),
                "template for {endpoint:?}"
            );
        } else {
            skipped += 1;
            assert_eq!(row["template"].as_str(), Some(endpoint));
        }
        assert_eq!(
            oembed::cache_key(url).as_deref(),
            row["cache_key"].get("value").and_then(Value::as_str),
            "cache_key({url:?})"
        );
    }
    assert!(
        cached >= 6 && skipped >= 2,
        "{cached} cached, {skipped} skipped"
    );
}

#[test]
fn a_cached_endpoint_round_trips() {
    let endpoint = "https://h/oembed?url=https://example.com/a&format=json";
    let template = oembed::endpoint_template(endpoint).expect("cacheable");
    assert_eq!(template, "https://h/oembed?url={url}&format=json");
    let (expanded, format) =
        oembed::parse_cached_endpoint(Some(&template), Some(Format::Json), "https://example.com/a")
            .expect("expands")
            .expect("cached");
    assert_eq!(
        expanded,
        "https://h/oembed?url=https%3A%2F%2Fexample.com%2Fa&format=json"
    );
    assert_eq!(format, Format::Json);

    assert!(matches!(
        oembed::parse_cached_endpoint(None, Some(Format::Json), "x"),
        Ok(None)
    ));
    assert!(matches!(
        oembed::parse_cached_endpoint(Some(&template), None, "x"),
        Ok(None)
    ));
}
