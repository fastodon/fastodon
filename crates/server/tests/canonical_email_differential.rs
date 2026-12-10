use crate::support::corpus::unescape_lenient;
use mastodon::{models::account, models::canonical_email};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

fn rows(name: &str) -> Vec<Vec<String>> {
    crate::support::corpus::tsv_with(&format!("{FIXTURES}{name}"), unescape_lenient)
        .into_iter()
        .skip(1)
        .collect()
}

fn list(cell: &str) -> Vec<String> {
    if cell.is_empty() {
        Vec::new()
    } else {
        cell.split('|').map(str::to_owned).collect()
    }
}

#[test]
fn canonicalize_email_matches_ruby() {
    for row in rows("canonical_email.tsv") {
        assert_eq!(
            canonical_email::canonicalize_email(&row[0]),
            row[1],
            "canonicalize_email({:?})",
            row[0]
        );
    }
}

#[test]
fn attribution_normalization_matches_ruby() {
    for row in rows("attribution_normalize.tsv") {
        let input = list(&row[0]);
        let refs: Vec<&str> = input.iter().map(String::as_str).collect();
        assert_eq!(
            account::normalize_attribution_domains(&refs),
            list(&row[1]),
            "normalize_attribution_domains({input:?})"
        );
    }
}

#[test]
fn can_be_attributed_from_matches_ruby() {
    let mut subject = account::Account::new("x");
    subject.attribution_domains = vec!["b.com".into(), "example.org".into()];

    for row in rows("can_be_attributed_from.tsv") {
        assert_eq!(
            subject.can_be_attributed_from(&row[0]),
            row[1] == "true",
            "can_be_attributed_from({:?})",
            row[0]
        );
    }
}
