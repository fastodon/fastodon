use mastodon::models::concerns::attachmentable::{self as attachmentable, Error};
use serde_json::Value;

#[test]
fn the_extension_pipeline_matches_rails() {
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/attachmentable.json")).expect("fixture");

    assert_eq!(
        fixture["max_matrix_limit"].as_u64(),
        Some(attachmentable::MAX_MATRIX_LIMIT)
    );
    assert_eq!(
        fixture["gif_matrix_limit"].as_u64(),
        Some(attachmentable::GIF_MATRIX_LIMIT)
    );
    let recorded_types: Vec<&str> = fixture["incorrect_content_types"]
        .as_array()
        .expect("types")
        .iter()
        .map(|value| value.as_str().unwrap())
        .collect();
    assert_eq!(recorded_types, attachmentable::INCORRECT_CONTENT_TYPES);

    let mut stripped = 0usize;
    let mut rewritten = 0usize;
    let mut no_ops = 0usize;

    for case in fixture["cases"].as_array().expect("cases") {
        let file_name = case["file_name"].as_str();
        let content_type = case["content_type"].as_str();
        let label = format!("fn={file_name:?} ct={content_type:?}");

        let actual = attachmentable::appropriate_extension(content_type, file_name);
        match case["appropriate_extension"]
            .get("value")
            .and_then(Value::as_str)
        {
            Some(expected) => {
                if expected.is_empty() {
                    stripped += 1;
                }
                assert_eq!(
                    actual.as_deref(),
                    Ok(expected),
                    "{label}: appropriate_extension"
                );
            }
            None => assert_eq!(
                actual,
                Err(Error::NoFileName),
                "{label}: appropriate_extension should fail"
            ),
        }

        let actual = attachmentable::set_file_extension(content_type, file_name)
            .expect("the blank guard makes this total");
        let expected = case["set_file_extension"]
            .get("value")
            .and_then(Value::as_str);
        match expected {
            None | Some("") => {
                no_ops += 1;
                assert_eq!(actual, None, "{label}: set_file_extension should no-op");
            }
            Some(expected) => {
                if Some(expected) != file_name {
                    rewritten += 1;
                }
                assert_eq!(
                    actual.as_deref(),
                    Some(expected),
                    "{label}: set_file_extension"
                );
            }
        }
    }

    assert!(stripped >= 3, "only {stripped} rows stripped the extension");
    assert!(rewritten >= 4, "only {rewritten} rows rewrote the name");
    assert!(no_ops >= 2, "only {no_ops} rows no-opped");

    for case in fixture["dimension_cases"]
        .as_array()
        .expect("dimension cases")
    {
        let name = case["file_name"].as_str().unwrap();
        let length = case["length"].as_u64().unwrap() as usize;
        let source = std::path::Path::new(env!("MASTODON_WORKSPACE_ROOT"))
            .join("crates/server/tests/fixtures/files")
            .join(name);
        let bytes = std::fs::read(source).unwrap();
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), &bytes[..length.min(bytes.len())]).unwrap();
        let expected = case["size"]
            .as_array()
            .map(|size| (size[0].as_u64().unwrap(), size[1].as_u64().unwrap()));
        assert_eq!(
            mastodon::support::paperclip::write::image_dimensions(file.path()),
            expected,
            "{name} truncated to {length}"
        );
    }
}
