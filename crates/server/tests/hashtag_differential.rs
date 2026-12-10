use crate::support::corpus::unhex_text;
use mastodon::app::lib::hashtag_normalizer::normalize;

const FIXTURE: &str = include_str!("fixtures/hashtag_normalizer.tsv");

#[test]
fn matches_ruby_on_every_fixture_case() {
    let mut checked = 0;
    let mut mismatches = Vec::new();

    for (line_number, line) in FIXTURE.lines().enumerate() {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }

        let (input_hex, expected_hex) = line.split_once('\t').expect("two columns per line");
        let input = unhex_text(input_hex);
        let expected = unhex_text(expected_hex);

        assert!(
            !expected.starts_with("!ERROR:"),
            "line {}: Ruby raised for input {input:?}: {expected}",
            line_number + 1
        );

        let actual = normalize(&input);
        if actual != expected {
            mismatches.push(format!(
                "  input {input:?} ({input_hex})\n    ruby: {expected:?}\n    rust: {actual:?}"
            ));
        }
        checked += 1;
    }

    assert!(checked > 500, "fixture looks truncated: {checked} cases");

    assert!(
        mismatches.is_empty(),
        "{} of {checked} cases diverge from Ruby:\n{}",
        mismatches.len(),
        mismatches.join("\n")
    );

    eprintln!("verified {checked} cases against Ruby");
}
