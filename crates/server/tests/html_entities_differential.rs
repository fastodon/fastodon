use crate::support::corpus::unhex;
use mastodon::vendor::html_entities::decode;

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/html_entities.tsv"
);

const REPLACEMENT: &str = "\u{FFFD}";

#[test]
fn decode_matches_ruby_except_for_declared_deviations() {
    let body = std::fs::read_to_string(FIXTURE)
        .unwrap_or_else(|err| panic!("{FIXTURE} should be readable ({err}); regenerate it"));

    let rows: Vec<&str> = body
        .lines()
        .filter(|line| !line.starts_with('#') && !line.trim().is_empty())
        .collect();

    assert!(
        rows.len() > 90,
        "corpus looks truncated: {} rows",
        rows.len()
    );

    let mut divergences = Vec::new();
    let mut declared = 0;

    for row in &rows {
        let (input_hex, expected) = row.split_once('\t').expect("every row has two columns");
        let input = String::from_utf8(unhex(input_hex)).expect("the corpus is UTF-8");
        let actual = decode(&input);

        if expected == "E_RANGE" {
            declared += 1;

            assert!(
                actual.contains(REPLACEMENT),
                "{input:?} is a declared deviation: expected U+FFFD, got {actual:?}"
            );
            continue;
        }

        let expected_text = String::from_utf8(unhex(expected)).expect("the corpus is UTF-8");
        if actual != expected_text {
            divergences.push(format!(
                "decode({input:?}) => {actual:?} but Ruby says {expected_text:?}"
            ));
        }
    }

    assert!(
        declared >= 8,
        "the corpus no longer carries the RangeError cases; regenerate it"
    );

    assert!(
        divergences.is_empty(),
        "{} of {} cases diverge:\n{}",
        divergences.len(),
        rows.len(),
        divergences.join("\n")
    );
}

#[test]
fn the_deviation_preserves_everything_around_the_bad_reference() {
    assert_eq!(decode("before &#xD800; after"), "before \u{FFFD} after");
    assert_eq!(decode("&amp; &#xD800; &amp;"), "& \u{FFFD} &");
    assert_eq!(decode("&#xD800;&#xD800;"), "\u{FFFD}\u{FFFD}");
    assert_eq!(decode("&#xD800"), "&#xD800");
}
