use crate::support::corpus::unhex_text;
use mastodon::app::lib::rss::{build, Channel, Item, MediaContent};
use mastodon::vendor::rfc822::Timestamp;
use serde_json::Value;

fn arg(op: &Value, i: usize) -> &str {
    op["args"][i].as_str().expect("string argument")
}

/// A content type argument: a string, or nil.
fn type_arg(op: &Value, i: usize) -> Option<&str> {
    let value = &op["args"][i];
    assert!(
        value.is_null() || value.is_string(),
        "type argument {value}"
    );
    value.as_str()
}

/// A size argument: an integer, or nil.
fn size_arg(op: &Value, i: usize) -> Option<i64> {
    let value = &op["args"][i];
    assert!(value.is_null() || value.is_i64(), "size argument {value}");
    value.as_i64()
}

fn timestamp(op: &Value) -> Timestamp {
    let date = op["date"].as_array().expect("date pair");
    Timestamp::new(
        date[0].as_i64().expect("epoch"),
        date[1].as_i64().expect("offset") as i32,
    )
}

fn ops_of(op: &Value) -> Vec<Value> {
    op.get("ops")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

fn apply_media(media: &mut MediaContent, ops: &[Value]) {
    for op in ops {
        match op["op"].as_str().expect("op name") {
            "medium" => media.medium(arg(op, 0)),
            "rating" => media.rating(arg(op, 0)),
            "description" => media.description(arg(op, 0)),
            "thumbnail" => media.thumbnail(arg(op, 0)),
            other => panic!("unknown media op {other}"),
        };
    }
}

fn apply_item(item: &mut Item, ops: &[Value]) {
    for op in ops {
        match op["op"].as_str().expect("op name") {
            "title" => item.title(arg(op, 0)),
            "link" => item.link(arg(op, 0)),
            "description" => item.description(arg(op, 0)),
            "category" => item.category(arg(op, 0)),
            "pub_date" => item.pub_date(timestamp(op)),
            "enclosure" => item.enclosure(arg(op, 0), type_arg(op, 1), size_arg(op, 2)),
            "media_content" => {
                let nested = ops_of(op);
                item.media_content(arg(op, 0), type_arg(op, 1), size_arg(op, 2), |media| {
                    apply_media(media, &nested);
                })
            }
            other => panic!("unknown item op {other}"),
        };
    }
}

fn apply_channel(doc: &mut Channel, ops: &[Value]) {
    for op in ops {
        match op["op"].as_str().expect("op name") {
            "title" => doc.title(arg(op, 0)),
            "link" => doc.link(arg(op, 0)),
            "description" => doc.description(arg(op, 0)),
            "generator" => doc.generator(arg(op, 0)),
            "icon" => doc.icon(arg(op, 0)),
            "logo" => doc.logo(arg(op, 0)),
            "image" => doc.image(arg(op, 0), arg(op, 1), arg(op, 2)),
            "last_build_date" => doc.last_build_date(timestamp(op)),
            "item" => {
                let nested = ops_of(op);
                doc.item(|item| apply_item(item, &nested))
            }
            other => panic!("unknown channel op {other}"),
        };
    }
}

#[test]
fn rss_builder_matches_ruby() {
    let fixture = include_str!("fixtures/rss.tsv");

    let mut checked = 0usize;
    let mut failures = Vec::new();

    for line in fixture.lines() {
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let (spec_hex, expected_hex) = line.split_once('\t').expect("two columns");
        let spec = unhex_text(spec_hex);
        let expected = unhex_text(expected_hex);

        let ops: Vec<Value> = serde_json::from_str(&spec).expect("fixture JSON");
        let actual = match build(|doc| apply_channel(doc, &ops)) {
            Ok(xml) => xml,
            Err(error) => format!("!ERROR:{error}"),
        };

        if actual != expected {
            failures.push(format!(
                "spec {spec}\n  ruby: {expected:?}\n  rust: {actual:?}"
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
        checked >= 80,
        "expected the full corpus, got {checked} cases"
    );
}
