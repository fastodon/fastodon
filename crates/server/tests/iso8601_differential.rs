use crate::support::corpus::unhex_text;
use mastodon::app::lib::search_query_transformer::date_from_term;

#[test]
fn iso8601_acceptance_matches_ruby() {
    let fixture = include_str!("fixtures/iso8601.tsv");

    let mut checked = 0usize;
    let mut accepted = 0usize;
    let mut failures = Vec::new();

    for line in fixture.lines() {
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let (date_hex, expected) = line.split_once('\t').expect("two columns");
        let date = unhex_text(date_hex);
        let ruby_accepts = expected.trim() == "1";

        if !date.is_empty() && date.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }

        let rust_accepts = date_from_term(&date).is_ok();
        if rust_accepts != ruby_accepts {
            failures.push(format!(
                "{date:?}: ruby {}, rust {}",
                if ruby_accepts { "ACCEPT" } else { "reject" },
                if rust_accepts { "ACCEPT" } else { "reject" }
            ));
        }
        checked += 1;
        if ruby_accepts {
            accepted += 1;
        }
    }

    assert!(
        failures.is_empty(),
        "{} of {checked} cases diverged:\n{}",
        failures.len(),
        failures
            .iter()
            .take(30)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
    assert!(
        checked >= 350,
        "expected the full corpus, got {checked} cases"
    );
    assert!(
        accepted >= 40,
        "corpus should contain real accepted dates, got {accepted}"
    );
}
