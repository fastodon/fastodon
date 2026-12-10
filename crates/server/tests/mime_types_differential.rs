use mastodon::vendor::mime_types;
use serde_json::Value;

#[test]
fn the_whole_table_and_the_hostile_lookups_match() {
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/mime_types.json")).expect("fixture");

    let table = fixture["table"].as_object().expect("table");
    assert!(table.len() > 3000, "table is {} types", table.len());
    for (content_type, extensions) in table {
        let expected: Vec<&str> = extensions
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_str().unwrap())
            .collect();
        assert_eq!(
            mime_types::extensions_for(content_type),
            expected.as_slice(),
            "extensions_for({content_type:?})"
        );
    }

    let mut known = 0usize;
    let mut unknown = 0usize;
    for row in fixture["lookups"].as_array().expect("lookups") {
        let content_type = row["content_type"].as_str().unwrap();
        let expected: Vec<&str> = row["extensions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_str().unwrap())
            .collect();
        if expected.is_empty() {
            unknown += 1;
        } else {
            known += 1;
        }
        assert_eq!(
            mime_types::extensions_for(content_type),
            expected.as_slice(),
            "extensions_for({content_type:?})"
        );
    }
    assert!(known >= 15, "only {known} lookups resolved");
    assert!(unknown >= 7, "only {unknown} lookups were unknown");
}
