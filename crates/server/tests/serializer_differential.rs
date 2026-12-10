use crate::support::corpus::unhex_text;
use mastodon::vendor::html5_serialize::serialize_fragment;
use mastodon::vendor::html_parse::parse_fragment;

#[test]
fn serializer_matches_nokogiri() {
    let fixture = include_str!("fixtures/html5_serialize.tsv");
    let mut total = 0;
    let mut agree = 0;
    let mut diffs = Vec::new();

    for line in fixture.lines() {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let mut columns = line.split('\t');
        let input = unhex_text(columns.next().unwrap());
        let expected = unhex_text(columns.next().unwrap());
        total += 1;

        let actual = serialize_fragment(&parse_fragment(&input));

        if actual == expected {
            agree += 1;
        } else {
            diffs.push(format!(
                "  {input:?}\n    nokogiri: {expected:?}\n    html5ever: {actual:?}"
            ));
        }
    }

    assert!(total > 70, "fixture looks truncated: {total} cases");
    assert!(
        diffs.is_empty(),
        "{} of {total} round trips differ from Nokogiri ({agree} agree):\n{}",
        diffs.len(),
        diffs.join("\n")
    );
}
