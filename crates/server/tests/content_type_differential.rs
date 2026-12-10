use std::path::{Path, PathBuf};

use mastodon::support::paperclip::content_type_detector as detector;
use mastodon::vendor::{base64, marcel, mime_types};
use serde_json::Value;

fn fixture() -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/content_type.json");
    serde_json::from_slice(&std::fs::read(&path).expect("content_type.json")).expect("JSON")
}

/// Upstream's `spec/fixtures/files`, which the real-file rows name.
fn fixture_files() -> PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/files")
}

fn text<'a>(row: &'a Value, key: &str) -> &'a str {
    row[key]
        .as_str()
        .unwrap_or_else(|| panic!("missing {key}: {row}"))
}

#[test]
fn real_files_detect_as_they_do_under_paperclip() {
    let fixture = fixture();
    let rows = fixture["real_files"].as_array().expect("real_files");
    assert!(
        rows.len() >= 20,
        "the corpus should cover the accepted formats"
    );

    for row in rows {
        let path = fixture_files().join(text(row, "name"));
        assert_eq!(
            detector::detect(&path),
            text(row, "detect"),
            "{}",
            text(row, "name")
        );
    }
}

#[test]
fn a_lying_name_never_beats_the_bytes() {
    let fixture = fixture();
    let rows = fixture["synthetic"].as_array().expect("synthetic");
    assert!(!rows.is_empty());

    let mut saw_disagreement = false;
    let mut saw_empty = false;
    for row in rows {
        let name = text(row, "name");
        let bytes = base64::decode64(text(row, "bytes_base64"));
        let expected = text(row, "detect");

        let directory = tempfile::tempdir().expect("tempdir");
        let path = directory.path().join(name);
        std::fs::write(&path, &bytes).expect("write");
        assert_eq!(detector::detect(&path), expected, "{name}");
        assert_eq!(
            marcel::mime_type_for(Some(&bytes), Some(name), None, None),
            text(row, "marcel"),
            "marcel {name}"
        );
        let possible: Vec<&str> = row["possible_types"]
            .as_array()
            .expect("possible_types")
            .iter()
            .map(|value| value.as_str().expect("str"))
            .collect();
        assert_eq!(
            mime_types::types_for(&path.to_string_lossy()),
            possible.as_slice(),
            "types_for {name}"
        );

        if name.ends_with(".txt") && expected.starts_with("image/") {
            saw_disagreement = true;
        }
        if expected == detector::EMPTY_TYPE {
            saw_empty = true;
        }
    }
    assert!(
        saw_disagreement,
        "no row has the name and the bytes disagreeing"
    );
    assert!(saw_empty, "no row exercises the empty-file branch");
}

#[test]
fn the_marcel_entry_point_matches_over_every_input_combination() {
    let fixture = fixture();
    let rows = fixture["marcel"].as_array().expect("marcel");
    assert!(!rows.is_empty());

    for row in rows {
        let data = row["bytes_base64"].as_str().map(base64::decode64);
        let actual = marcel::mime_type_for(
            data.as_deref(),
            row["name"].as_str(),
            row["extension"].as_str(),
            row["declared_type"].as_str(),
        );
        assert_eq!(actual, text(row, "type"), "{row}");
    }
}
