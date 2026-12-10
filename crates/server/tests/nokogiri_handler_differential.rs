use crate::support::corpus::unhex;
use mastodon::app::lib::nokogiri_handler::{case_fold, casecmp, link_rel_include};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

fn read(name: &str) -> String {
    let path = format!("{FIXTURES}{name}");

    std::fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("{path} should be readable ({err}); regenerate it"))
}

#[test]
fn the_predicates_match_ruby() {
    let body = read("nokogiri_handler.tsv");
    let rows: Vec<&str> = body
        .lines()
        .filter(|line| !line.starts_with('#') && !line.trim().is_empty())
        .collect();

    assert!(
        rows.len() > 600,
        "corpus looks truncated: {} rows",
        rows.len()
    );

    let mut divergences = Vec::new();

    for row in &rows {
        let columns: Vec<&str> = row.split('\t').collect();
        let left = String::from_utf8(unhex(columns[1])).expect("the corpus is UTF-8");
        let right = String::from_utf8(unhex(columns[2])).expect("the corpus is UTF-8");

        let actual = match columns[0] {
            "link_rel_include" => link_rel_include(&left, &right),
            "casecmp" => casecmp(&left, &right),
            other => panic!("unknown function {other:?} in the fixture"),
        };

        assert_ne!(
            columns[3], "NIL",
            "{}({left:?}, {right:?}) returned nil, which the port treats as unreachable",
            columns[0]
        );

        let expected = columns[3] == "T";
        if actual != expected {
            divergences.push(format!(
                "{}({left:?}, {right:?}) => {actual} but Ruby says {expected}",
                columns[0]
            ));
        }
    }

    assert!(
        divergences.is_empty(),
        "{} of {} cases diverge:\n{}",
        divergences.len(),
        rows.len(),
        divergences.join("\n")
    );
}

#[test]
fn ruby_string_downcase_is_rubys_downcase_across_the_whole_code_space() {
    let body = read("ruby_downcase.tsv");

    let mut expected: std::collections::HashMap<char, String> = std::collections::HashMap::new();
    for line in body
        .lines()
        .filter(|line| !line.starts_with('#') && !line.trim().is_empty())
    {
        let (codepoint, lowered) = line.split_once('\t').expect("two columns");
        let key = char::from_u32(codepoint.parse().expect("numeric")).expect("scalar");
        let value: String = lowered
            .split(' ')
            .map(|point| char::from_u32(point.parse().expect("numeric")).expect("scalar"))
            .collect();

        expected.insert(key, value);
    }

    assert!(
        expected.len() > 1400,
        "downcase corpus looks truncated: {} entries",
        expected.len()
    );

    let mut divergences = Vec::new();

    for codepoint in 0..=0x10FFFF_u32 {
        let Some(character) = char::from_u32(codepoint) else {
            continue;
        };

        let rust = mastodon::vendor::ruby_string::downcase(&character.to_string());
        let ruby = expected
            .get(&character)
            .cloned()
            .unwrap_or_else(|| character.to_string());

        if rust != ruby {
            divergences.push(format!("U+{codepoint:04X}: Rust {rust:?} vs Ruby {ruby:?}"));
        }
    }

    assert!(
        divergences.is_empty(),
        "{} codepoints diverge between ruby_string::downcase and Ruby downcase:\n{}",
        divergences.len(),
        divergences
            .iter()
            .take(20)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}

#[test]
fn the_folding_table_covers_the_cases_that_motivate_it() {
    assert_eq!(case_fold("ß"), "ss");
    assert_eq!(case_fold("ﬁ"), "fi");
    assert_eq!(case_fold("ſ"), "s");
    assert_eq!(case_fold("K"), "k");
    assert_eq!(case_fold("Σ"), "σ");
    assert_eq!(case_fold("ς"), "σ");
    assert_eq!(case_fold("ẞ"), "ss");
    for input in ["ß", "ﬁ", "Straße", "ΣΊΣΥΦΟΣ", "og:TITLE"] {
        assert_eq!(case_fold(&case_fold(input)), case_fold(input), "{input}");
    }
}
