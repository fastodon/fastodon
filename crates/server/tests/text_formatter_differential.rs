use std::collections::HashMap;

use crate::support::corpus::unhex_text;
use mastodon::app::lib::text_formatter::{Account, Context, Options, TextFormatter};

struct FixtureContext;

impl Context for FixtureContext {
    fn tag_url(&self, hashtag: &str) -> String {
        format!("https://local.example/tags/{hashtag}")
    }

    fn is_local_domain(&self, domain: Option<&str>) -> bool {
        domain == Some("local.example")
    }

    fn find_mention(&self, username: &str, domain: Option<&str>) -> Option<Account> {
        if username.to_lowercase().starts_with("missing") {
            return None;
        }
        Some(account(username, domain))
    }
}

fn account(username: &str, domain: Option<&str>) -> Account {
    Account {
        username: username.to_string(),
        domain: domain.map(str::to_string),
        pretty_acct: match domain {
            Some(domain) => format!("{username}@{domain}"),
            None => username.to_string(),
        },
        url: format!("https://local.example/@{username}"),
    }
}

fn options_for(label: &str) -> Options {
    let base = Options::new();
    match label {
        "default" => base,
        "no_multiline" => Options {
            multiline: false,
            ..base
        },
        "with_domains" => Options {
            with_domains: true,
            ..base
        },
        "with_rel_me" => Options {
            with_rel_me: true,
            ..base
        },
        "preloaded_local_only" => Options {
            preloaded_accounts: Some(vec![account("bob", None)]),
            ..base
        },
        "preloaded_remote_only" => Options {
            preloaded_accounts: Some(vec![account("bob", Some("other.example"))]),
            ..base
        },
        "preloaded_ambiguous" => Options {
            preloaded_accounts: Some(vec![
                account("bob", None),
                account("bob", Some("other.example")),
            ]),
            ..base
        },
        "preloaded_empty" => Options {
            preloaded_accounts: Some(Vec::new()),
            ..base
        },
        "quoted_present" => Options {
            quoted_status_url: Some("https://example.com/s/1".into()),
            ..base
        },
        "quoted_blank" => Options {
            quoted_status_url: Some(String::new()),
            ..base
        },
        "quoted_present_no_multiline" => Options {
            quoted_status_url: Some("https://example.com/s/1".into()),
            multiline: false,
            ..base
        },
        "quoted_blank_no_multiline" => Options {
            quoted_status_url: Some(String::new()),
            multiline: false,
            ..base
        },
        other => panic!("unknown option set {other}"),
    }
}

#[test]
fn text_formatter_matches_ruby() {
    let fixture = include_str!("fixtures/text_formatter.tsv");

    let mut checked = 0usize;
    let mut per_label: HashMap<&str, usize> = HashMap::new();
    let mut failures = Vec::new();

    for line in fixture.lines() {
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let mut columns = line.split('\t');
        let text = unhex_text(columns.next().expect("text column"));
        let label = columns.next().expect("options column");
        let expected = unhex_text(columns.next().expect("html column"));

        assert!(
            !expected.starts_with('!'),
            "fixture should contain no upstream errors, got {expected} for {text:?}"
        );

        let actual = TextFormatter::new(&text, options_for(label), &FixtureContext).to_html();

        if actual != expected {
            failures.push(format!(
                "text {text:?} [{label}]\n  ruby: {expected:?}\n  rust: {actual:?}"
            ));
        }
        checked += 1;
        *per_label.entry(label_key(label)).or_default() += 1;
    }

    assert!(
        failures.is_empty(),
        "{} of {checked} cases diverged:\n{}",
        failures.len(),
        failures
            .iter()
            .take(20)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );

    assert!(
        checked >= 2000,
        "expected the full corpus, got {checked} cases"
    );
    for label in [
        "default",
        "no_multiline",
        "with_domains",
        "with_rel_me",
        "preloaded",
        "quoted",
    ] {
        assert!(
            per_label.get(label).is_some_and(|&n| n > 0),
            "option set {label} was never exercised"
        );
    }
}

fn label_key(label: &str) -> &'static str {
    if label.starts_with("preloaded") {
        "preloaded"
    } else if label.starts_with("quoted") {
        "quoted"
    } else if label == "default" {
        "default"
    } else if label == "no_multiline" {
        "no_multiline"
    } else if label == "with_domains" {
        "with_domains"
    } else {
        "with_rel_me"
    }
}
