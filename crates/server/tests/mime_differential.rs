use mastodon::support::action_dispatch::mime::{self, MimeType, Negotiation};
use serde_json::Value;

fn document() -> Value {
    serde_json::from_str(include_str!("fixtures/mime.json")).expect("valid JSON")
}

fn order_for(name: &str) -> MimeType {
    match name {
        "all" => mime::all(),
        other => mime::by_extension(other)
            .cloned()
            .unwrap_or_else(|| panic!("unregistered order entry {other}")),
    }
}

#[test]
fn the_mime_registry_matches_rails_after_mastodons_initializer() {
    let document = document();

    assert_eq!(mime::json().string, document["json"].as_str().unwrap());
    assert_eq!(
        mime::by_extension("xml").unwrap().string,
        document["xml"].as_str().unwrap()
    );
    assert_eq!(mime::html().string, document["html"].as_str().unwrap());

    for row in document["lookup"].as_array().expect("lookup") {
        let input = row["input"].as_str().expect("input");
        let mime = mime::lookup(input);
        assert_eq!(
            mime.string,
            row["string"].as_str().unwrap(),
            "lookup {input}"
        );
        assert_eq!(
            mime.symbol.as_deref(),
            row["symbol"].as_str(),
            "lookup symbol {input}"
        );
    }

    for row in document["extensions"].as_array().expect("extensions") {
        let input = row["input"].as_str().expect("input");
        let mime = mime::by_extension(input);
        assert_eq!(
            mime.map(|mime| mime.string.as_str()),
            row["string"].as_str(),
            "extension {input}"
        );
        assert_eq!(
            mime.and_then(|mime| mime.symbol.as_deref()),
            row["symbol"].as_str(),
            "extension symbol {input}"
        );
    }
}

#[test]
fn accept_header_parsing_matches_rails() {
    for row in document()["parse"].as_array().expect("parse") {
        let input = row["input"].as_str().expect("input");
        let expected: Vec<&str> = row["types"]
            .as_array()
            .expect("types")
            .iter()
            .map(|value| value.as_str().expect("type"))
            .collect();
        let parsed: Vec<String> = mime::parse(input)
            .into_iter()
            .map(|mime| mime.string)
            .collect();
        assert_eq!(parsed, expected, "parse {input:?}");
    }
}

#[test]
fn request_formats_and_respond_to_negotiation_match_rails() {
    for row in document()["formats"].as_array().expect("formats") {
        let accept = row["accept"].as_str();
        let path = row["path"].as_str().expect("path");
        let route_format = row["format"].as_str();
        let xhr = row["xhr"].as_bool().expect("xhr");
        let negotiation = Negotiation {
            route_format,
            accept,
            content_type: None,
            xhr,
            path,
        };
        let label = format!("accept={accept:?} path={path} format={route_format:?} xhr={xhr}");

        let expected: Vec<&str> = row["formats"]
            .as_array()
            .expect("formats")
            .iter()
            .map(|value| value.as_str().expect("format"))
            .collect();
        let formats = mime::formats(&negotiation);
        let actual: Vec<String> = formats.iter().map(|mime| mime.string.clone()).collect();
        assert_eq!(actual, expected, "formats {label}");

        for entry in row["negotiations"].as_array().expect("negotiations") {
            let order: Vec<MimeType> = entry["order"]
                .as_array()
                .expect("order")
                .iter()
                .map(|value| order_for(value.as_str().expect("order entry")))
                .collect();
            let names: Vec<&str> = entry["order"]
                .as_array()
                .unwrap()
                .iter()
                .map(|value| value.as_str().unwrap())
                .collect();
            let negotiated = mime::negotiate_mime(&formats, &order);
            assert_eq!(
                negotiated.map(|mime| mime.string),
                entry["result"].as_str().map(str::to_owned),
                "negotiate {names:?} for {label}"
            );
        }
    }
}
