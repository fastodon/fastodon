use crate::support::corpus::unhex_text;
use mastodon::vendor::sanitize::sanitize_oembed_fragment;

#[test]
fn sanitize_oembed_matches_ruby() {
    let fixture = include_str!("fixtures/sanitize_oembed_end_to_end.tsv");
    let mut checked = 0;
    let mut mismatches = Vec::new();

    for line in fixture.lines() {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let mut columns = line.split('\t');
        let input = unhex_text(columns.next().expect("input column"));
        let expected = unhex_text(columns.next().expect("output column"));
        checked += 1;

        let actual = sanitize_oembed_fragment(&input);
        if actual != expected {
            mismatches.push(format!(
                "  {input:?}\n    ruby: {expected:?}\n    rust: {actual:?}"
            ));
        }
    }

    assert!(checked > 40, "fixture looks truncated: {checked} cases");
    assert!(
        mismatches.is_empty(),
        "{} of {checked} documents sanitize differently:\n{}",
        mismatches.len(),
        mismatches.join("\n")
    );
}
