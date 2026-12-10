use crate::support::corpus::unhex_text;
use mastodon::vendor::ox_dump::{dump, DocChild, Document, Element, Instruct};
use serde_json::Value;

fn attrs_of(spec: &Value) -> Vec<(String, String)> {
    spec.get("attrs")
        .and_then(Value::as_array)
        .map(|pairs| {
            pairs
                .iter()
                .map(|pair| {
                    let pair = pair.as_array().expect("attr pair");
                    (
                        pair[0].as_str().expect("attr name").to_string(),
                        pair[1].as_str().expect("attr value").to_string(),
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

fn build_element(spec: &Value) -> Element {
    let mut element = Element::new(spec["name"].as_str().expect("element name"));
    for (name, value) in attrs_of(spec) {
        element.set(name, value);
    }
    if let Some(children) = spec.get("children").and_then(Value::as_array) {
        for child in children {
            match (child.get("el"), child.get("text")) {
                (Some(el), _) => element.push_element(build_element(el)),
                (_, Some(text)) => element.push_text(text.as_str().expect("text node")),
                _ => panic!("unknown child node: {child}"),
            };
        }
    }
    element
}

fn build_document(nodes: &[Value]) -> Document {
    let mut document = Document::new();
    for node in nodes {
        match (node.get("instruct"), node.get("el")) {
            (Some(spec), _) => {
                let mut instruct = Instruct::new(spec["target"].as_str().expect("target"));
                for (name, value) in attrs_of(spec) {
                    instruct.set(name, value);
                }
                document.push_instruct(instruct);
            }
            (_, Some(spec)) => {
                document.push_element(build_element(spec));
            }
            _ => panic!("unknown document node: {node}"),
        }
    }
    document
}

#[test]
fn ox_dump_matches_the_real_gem() {
    let fixture = include_str!("fixtures/ox_dump.tsv");

    let mut checked = 0usize;
    let mut failures = Vec::new();

    for line in fixture.lines() {
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let (spec_hex, expected_hex) = line.split_once('\t').expect("two columns");
        let spec = unhex_text(spec_hex);
        let expected = unhex_text(expected_hex);

        let nodes: Vec<Value> = serde_json::from_str(&spec).expect("fixture JSON");
        let actual = match dump(&build_document(&nodes)) {
            Ok(xml) => xml,
            Err(error) => format!("!ERROR:{error}"),
        };

        if actual != expected {
            failures.push(format!(
                "spec {spec}\n  ox:   {expected:?}\n  rust: {actual:?}"
            ));
        }
        checked += 1;
    }

    assert!(
        failures.is_empty(),
        "{} of {checked} cases diverged:\n{}",
        failures.len(),
        failures.join("\n")
    );
    assert!(
        checked >= 150,
        "expected the full corpus, got {checked} cases"
    );
}

#[test]
fn the_rss_document_frame_is_exact() {
    let mut document = Document::new();
    let mut instruct = Instruct::new("xml");
    instruct.set("version", "1.0").set("encoding", "UTF-8");
    document.push_instruct(instruct);

    let mut rss = Element::new("rss");
    rss.set("version", "2.0")
        .set("xmlns:webfeeds", "http://webfeeds.org/rss/1.0")
        .set("xmlns:media", "http://search.yahoo.com/mrss/");
    let mut channel = Element::new("channel");
    let mut title = Element::new("title");
    title.push_text("Hello");
    channel.push_element(title);
    rss.push_element(channel);
    document.push_element(rss);

    assert_eq!(
        dump(&document).unwrap(),
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <rss version=\"2.0\" xmlns:webfeeds=\"http://webfeeds.org/rss/1.0\" xmlns:media=\"http://search.yahoo.com/mrss/\">\n\
         \x20 <channel>\n\
         \x20   <title>Hello</title>\n\
         \x20 </channel>\n\
         </rss>\n"
    );

    assert!(matches!(document.children[0], DocChild::Instruct(_)));
}
