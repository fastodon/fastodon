use std::collections::HashSet;

use crate::support::corpus::{unhex, unhex_text};
use mastodon::app::lib::link_details_extractor::{Context, LinkDetailsExtractor};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

struct RailsContext {
    locales: HashSet<String>,
}

impl Context for RailsContext {
    fn supported_locales(&self) -> &HashSet<String> {
        &self.locales
    }
}

fn context() -> RailsContext {
    let path = format!("{FIXTURES}search_locales.txt");
    let body = std::fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("{path} should be readable ({err}); regenerate it"));

    let locales: HashSet<String> = body
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_owned)
        .collect();

    assert!(
        locales.len() > 200,
        "locale list looks truncated: {}",
        locales.len()
    );

    RailsContext { locales }
}

const ACCESSORS: [&str; 19] = [
    "title",
    "description",
    "published_at",
    "image",
    "image_alt",
    "canonical_url",
    "provider_name",
    "provider_url",
    "author_name",
    "author_url",
    "author_account",
    "embed_url",
    "language",
    "type",
    "link_type",
    "html",
    "width",
    "height",
    "icon",
];

fn is_declared_deviation(cell: &str) -> bool {
    matches!(
        cell,
        "E_TYPE" | "E_NOMETHOD" | "E_RANGE" | "E_JSON" | "E_ENCODING"
    )
}

#[test]
fn link_details_match_ruby_except_for_declared_deviations() {
    let context = context();
    let path = format!("{FIXTURES}link_details.tsv");
    let body = std::fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("{path} should be readable ({err}); regenerate it"));

    let rows: Vec<Vec<&str>> = body
        .lines()
        .filter(|line| !line.starts_with('#') && !line.trim().is_empty())
        .map(|line| line.split('\t').collect())
        .collect();

    assert!(
        rows.len() > 90,
        "corpus looks truncated: {} rows",
        rows.len()
    );

    let mut divergences = Vec::new();
    let mut declared = 0;
    let mut compared = 0;

    for row in &rows {
        let label = row[0];
        let url = unhex_text(row[1]);
        let html = unhex_text(row[2]);

        let extractor = LinkDetailsExtractor::new(&url, &html, &context)
            .unwrap_or_else(|err| panic!("{label}: the original url should parse ({err:?})"));

        let actual: Vec<String> = vec![
            extractor.title(),
            extractor.description(),
            opt(extractor.published_at()),
            opt(extractor.image()),
            opt(extractor.image_alt()),
            extractor.canonical_url(),
            extractor.provider_name(),
            opt(extractor.provider_url()),
            extractor.author_name(),
            opt(extractor.author_url()),
            opt(extractor.author_account()),
            opt(extractor.embed_url()),
            opt(extractor.language()),
            format!("S{}", extractor.kind()),
            format!("S{}", extractor.link_type()),
            opt(extractor.html()),
            opt(extractor.width()),
            opt(extractor.height()),
            opt(extractor.icon()),
        ];

        for (index, accessor) in ACCESSORS.iter().enumerate() {
            let expected = row[index + 3];

            if is_declared_deviation(expected) {
                declared += 1;
                continue;
            }

            compared += 1;

            let produced = &actual[index];
            let expected_text = if expected == "NIL" {
                "\u{0}NIL".to_owned()
            } else if let Some(symbol) = expected.strip_prefix('S') {
                format!("S{symbol}")
            } else {
                unhex_text(expected)
            };

            if produced != &expected_text {
                divergences.push(format!(
                    "[{label}] {accessor} => {produced:?} but Ruby says {expected_text:?}"
                ));
            }
        }
    }

    assert!(
        declared > 60,
        "the corpus no longer carries the crash cases; regenerate it ({declared} found)"
    );
    assert!(
        compared > 1200,
        "too few columns actually compared: {compared}"
    );

    assert!(
        divergences.is_empty(),
        "{} of {compared} compared columns diverge:\n{}",
        divergences.len(),
        divergences.join("\n")
    );
}

fn opt(value: Option<String>) -> String {
    match value {
        Some(text) => text,
        None => "\u{0}NIL".to_owned(),
    }
}

/// Where Fastodon's charset handling (chardetng and encoding_rs) knowingly differs from upstream's
/// (charlock_holmes, which is ICU), with what Fastodon produces instead: (label, accessor, value).
/// ICU decodes bytes 0x80-0x9F of ISO-8859-1 as C1 control characters; encoding_rs decodes them as
/// windows-1252 does, like browsers.
const ENCODING_DIVERGENCES: [(&str, &str, &str); 1] =
    [("invalid utf8 header", "title", "\u{20ac}\u{201c}\u{e9}")];

#[test]
fn byte_decoding_matches_charlock_holmes_and_nokogiri() {
    let context = context();
    let path = format!("{FIXTURES}link_details_encoding.tsv");
    let body = std::fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("{path} should be readable ({err}); regenerate it"));
    let mut divergences = Vec::new();
    let mut count = 0;
    let mut declared = 0;
    let mut pinned = 0;

    for row in body
        .lines()
        .filter(|line| !line.starts_with('#') && !line.trim().is_empty())
        .map(|line| line.split('\t').collect::<Vec<_>>())
    {
        count += 1;
        let label = row[0];
        let charset = (row[1] != "NIL").then(|| unhex_text(row[1]));
        let extractor = LinkDetailsExtractor::new_bytes(
            "https://example.com/dog.html?tracking=123",
            &unhex(row[2]),
            charset.as_deref(),
            &context,
        )
        .unwrap_or_else(|error| panic!("{label}: URL should parse ({error:?})"));
        let actual = [extractor.title(), extractor.description()];

        for (accessor, produced, expected) in ["title", "description"]
            .into_iter()
            .zip(actual)
            .zip(&row[3..])
            .map(|((accessor, produced), expected)| (accessor, produced, *expected))
        {
            if is_declared_deviation(expected) {
                declared += 1;
                continue;
            }
            let expected = unhex_text(expected);
            if let Some((_, _, fastodon)) = ENCODING_DIVERGENCES
                .iter()
                .find(|(case, field, _)| *case == label && *field == accessor)
            {
                pinned += 1;
                assert_ne!(
                    expected, *fastodon,
                    "[{label}] {accessor} now matches Ruby; unlist it"
                );
                if produced != *fastodon {
                    divergences.push(format!(
                        "[{label}] {accessor} => {produced:?} but the pinned divergence is {fastodon:?}"
                    ));
                }
            } else if produced != expected {
                divergences.push(format!(
                    "[{label}] {accessor} => {produced:?} but Ruby says {expected:?}"
                ));
            }
        }
    }

    assert_eq!(count, 15, "encoding corpus changed or is truncated");
    assert_eq!(declared, 2, "invalid-meta crash case is not pinned");
    assert_eq!(
        pinned,
        ENCODING_DIVERGENCES.len(),
        "a listed divergence is not in the corpus"
    );
    assert!(
        divergences.is_empty(),
        "{} encoding results diverge:\n{}",
        divergences.len(),
        divergences.join("\n")
    );
}
