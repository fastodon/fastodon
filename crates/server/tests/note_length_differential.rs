use crate::support::corpus::unescape_lenient;
use mastodon::validators::note_length;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

fn rows(name: &str) -> Vec<Vec<String>> {
    crate::support::corpus::tsv_with(&format!("{FIXTURES}{name}"), unescape_lenient)
        .into_iter()
        .skip(1)
        .collect()
}

#[test]
fn countable_text_and_too_long_match_ruby() {
    let mut checked = 0;
    for row in rows("note_length.tsv") {
        let value = &row[0];
        let expected_countable = &row[1];
        let expected_graphemes: usize = row[2].parse().expect("graphemes is a number");
        let expected_too_long = row[3] == "true";

        let countable = note_length::countable_text(Some(value));
        assert_eq!(
            &countable, expected_countable,
            "countable_text for {value:?}"
        );

        assert_eq!(
            note_length::is_too_long(Some(value), 500),
            expected_too_long,
            "too_long(500) for {value:?}"
        );
        assert_eq!(
            mastodon::validators::grapheme_count(&countable),
            expected_graphemes,
            "grapheme count for {value:?}"
        );
        checked += 1;
    }
    assert!(
        checked >= 30,
        "expected a substantial corpus, got {checked}"
    );
}

#[test]
fn a_small_maximum_matches_ruby() {
    for row in rows("note_length_small.tsv") {
        let value = &row[0];
        assert_eq!(
            note_length::countable_text(Some(value)),
            row[1],
            "small countable for {value:?}"
        );
        assert_eq!(
            note_length::is_too_long(Some(value), 10),
            row[2] == "true",
            "too_long(10) for {value:?}"
        );
    }
}

#[test]
fn a_nil_note_is_empty() {
    assert_eq!(note_length::countable_text(None), "");
    assert!(!note_length::is_too_long(None, 0));
}
