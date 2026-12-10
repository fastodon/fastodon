use crate::support::corpus::{boolean, unescape};
use mastodon::models::domain_block::{self, domain_variants, DomainBlock, Policy, Severity};
use mastodon::models::email_domain_block::{self, EmailDomainBlock};
use mastodon::validators::domain_validator;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

fn severity(cell: &str) -> Severity {
    Severity::from_name(cell).unwrap_or_else(|| panic!("unknown severity {cell:?}"))
}

fn raw_rows(name: &str) -> Vec<Vec<String>> {
    crate::support::corpus::tsv_with(&format!("{FIXTURES}{name}"), unescape)
}

fn rows(name: &str) -> Vec<Vec<String>> {
    raw_rows(name)
        .into_iter()
        .skip_while(|row| row[0].starts_with('#'))
        .skip(1)
        .collect()
}

fn table_header(name: &str) -> Vec<String> {
    let first = raw_rows(name)
        .into_iter()
        .next()
        .expect("a non-empty fixture");

    assert_eq!(
        first[0], "# table",
        "{name} must lead with its table header"
    );

    first.into_iter().skip(1).collect()
}

#[test]
fn domain_variants_match_ruby() {
    let corpus = rows("domain_variants.tsv");
    assert!(corpus.len() > 60, "corpus shrank to {}", corpus.len());

    for row in &corpus {
        let (domain, expected) = (&row[0], &row[1]);

        let actual = domain_variants(domain).join("|");

        assert_eq!(&actual, expected, "domain_variants({domain:?})");
    }
}

#[test]
fn the_severity_integers_match_the_rails_enum() {
    let corpus = rows("domain_block_severities.tsv");
    assert_eq!(corpus.len(), 3, "a severity was added or removed");

    for row in &corpus {
        let severity = severity(&row[0]);
        let expected: i32 = row[1].parse().expect("an integer cell");

        assert_eq!(severity.as_i32(), expected, "{} stores {expected}", row[0]);
        assert_eq!(Severity::from_i32(expected), Some(severity));
    }
}

#[test]
fn domain_validator_matches_ruby() {
    let corpus = rows("domain_validator.tsv");
    assert!(corpus.len() > 70, "corpus shrank to {}", corpus.len());

    for row in &corpus {
        let (domain, expected) = (&row[0], boolean(&row[1]));

        assert_eq!(
            domain_validator::is_compliant(domain),
            expected,
            "compliant?({domain:?})"
        );
    }
}

#[test]
fn domain_validator_acct_matches_ruby() {
    let corpus = rows("domain_validator_acct.tsv");
    assert!(corpus.len() >= 13, "corpus shrank to {}", corpus.len());

    assert!(corpus.iter().any(|row| boolean(&row[1])));
    assert!(corpus.iter().any(|row| !boolean(&row[1])));

    for row in &corpus {
        let (acct, expected_valid) = (&row[0], boolean(&row[1]));

        let added_error = domain_validator::is_compliant_acct(acct) == Some(false);

        assert_eq!(!added_error, expected_valid, "acct validation of {acct:?}");
    }
}

#[test]
fn the_acct_form_discards_everything_past_the_second_field() {
    assert_eq!(domain_validator::is_compliant_acct("a@b@c"), Some(true));
    assert_eq!(
        domain_validator::is_compliant_acct("a@example.com@junk"),
        Some(true)
    );
    assert!(email_domain_block::is_blocked(&email_store(), &["a@b@c"]));
}

#[test]
fn per_record_behaviour_matches_ruby() {
    let corpus = rows("domain_block_records.tsv");
    assert!(corpus.len() > 300, "corpus shrank to {}", corpus.len());

    for row in &corpus {
        let block = DomainBlock {
            domain: row[0].clone(),
            severity: severity(&row[1]),
            reject_media: boolean(&row[2]),
            reject_reports: boolean(&row[3]),
            obfuscate: boolean(&row[4]),
        };

        let subject = format!(
            "{:?} {} {:?}",
            block.domain,
            row[1],
            (&row[2], &row[3], &row[4])
        );

        assert_eq!(
            block
                .policies()
                .iter()
                .map(|policy| policy.name())
                .collect::<Vec<_>>()
                .join("|"),
            row[5],
            "policies for {subject}"
        );
        assert_eq!(block.public_domain(), row[6], "public_domain for {subject}");
        assert_eq!(block.domain_digest(), row[7], "domain_digest for {subject}");
    }
}

#[test]
fn stricter_than_matches_ruby_over_every_ordered_pair() {
    let corpus = rows("domain_block_stricter.tsv");

    assert_eq!(corpus.len(), 144, "the sweep is no longer exhaustive");

    for row in &corpus {
        let left = DomainBlock {
            domain: "a.test".into(),
            severity: severity(&row[0]),
            reject_media: boolean(&row[1]),
            reject_reports: boolean(&row[2]),
            obfuscate: false,
        };
        let right = DomainBlock {
            domain: "b.test".into(),
            severity: severity(&row[3]),
            reject_media: boolean(&row[4]),
            reject_reports: boolean(&row[5]),
            obfuscate: false,
        };

        assert_eq!(
            left.stricter_than(&right),
            boolean(&row[6]),
            "{:?} stricter_than {:?}",
            (&row[0], &row[1], &row[2]),
            (&row[3], &row[4], &row[5])
        );
    }
}

#[test]
fn stricter_than_is_reflexive() {
    let corpus = rows("domain_block_stricter.tsv");

    let reflexive = corpus
        .iter()
        .filter(|row| row[0..3] == row[3..6])
        .collect::<Vec<_>>();

    assert_eq!(reflexive.len(), 12, "one row per combination");
    assert!(
        reflexive.iter().all(|row| boolean(&row[6])),
        "a block stopped being stricter than itself"
    );
}

fn block_store() -> Vec<DomainBlock> {
    table_header("domain_block_rule_for.tsv")
        .iter()
        .map(|entry| {
            let fields: Vec<&str> = entry.split(',').collect();
            assert_eq!(fields.len(), 5, "malformed table entry {entry:?}");

            DomainBlock {
                domain: fields[0].into(),
                severity: severity(fields[1]),
                reject_media: boolean(fields[2]),
                reject_reports: boolean(fields[3]),
                obfuscate: boolean(fields[4]),
            }
        })
        .collect()
}

#[test]
fn rule_for_matches_ruby() {
    let store = block_store();
    assert_eq!(store.len(), 12, "the table changed; regenerate the fixture");

    let corpus = rows("domain_block_rule_for.tsv");
    assert!(corpus.len() > 80, "corpus shrank to {}", corpus.len());

    let matched = corpus.iter().filter(|row| !row[2].is_empty()).count();
    assert!(
        matched > 30,
        "only {matched} queries matched; the corpus is weak"
    );

    for row in &corpus {
        let query = if boolean(&row[1]) {
            None
        } else {
            Some(row[0].as_str())
        };

        let rule = domain_block::rule_for(&store, query);

        assert_eq!(
            rule.as_ref()
                .map(|block| block.domain.as_str())
                .unwrap_or(""),
            row[2],
            "rule_for({query:?})"
        );

        assert_eq!(
            domain_block::is_suspended(&store, query),
            boolean(&row[4]),
            "suspend?({query:?})"
        );
        assert_eq!(
            domain_block::is_silenced(&store, query),
            boolean(&row[5]),
            "silence?({query:?})"
        );
        assert_eq!(
            domain_block::rejects_media(&store, query),
            boolean(&row[6]),
            "reject_media?({query:?})"
        );
        assert_eq!(
            domain_block::rejects_reports(&store, query),
            boolean(&row[7]),
            "reject_reports?({query:?})"
        );
    }
}

#[test]
fn an_unparseable_domain_is_never_blocked() {
    let store = block_store();

    for domain in [
        "a b.com",
        "a@b.com",
        "a\"b.com",
        "a<b.com",
        "\u{a0}example.com",
    ] {
        assert_eq!(
            domain_block::rule_for(&store, Some(domain)),
            None,
            "{domain:?} must not match"
        );
    }
}

fn email_store() -> Vec<EmailDomainBlock> {
    table_header("email_domain_block.tsv")
        .iter()
        .map(|entry| {
            let fields: Vec<&str> = entry.split(',').collect();
            assert_eq!(fields.len(), 2, "malformed table entry {entry:?}");

            EmailDomainBlock::new(fields[0], boolean(fields[1]))
        })
        .collect()
}

fn email_inputs(query: &str) -> Vec<String> {
    match query {
        "<nil>" | "<empty-array>" => Vec::new(),
        other => match other
            .strip_prefix("<array:")
            .and_then(|r| r.strip_suffix('>'))
        {
            Some(list) => list.split(',').map(str::to_owned).collect(),
            None => vec![other.to_owned()],
        },
    }
}

#[test]
fn email_domain_block_matches_ruby() {
    let store = email_store();
    assert_eq!(store.len(), 6, "the table changed; regenerate the fixture");

    let corpus = rows("email_domain_block.tsv");
    assert!(corpus.len() > 25, "corpus shrank to {}", corpus.len());

    for column in [1, 2] {
        assert!(
            corpus.iter().any(|row| boolean(&row[column]))
                && corpus.iter().any(|row| !boolean(&row[column])),
            "column {column} is constant across the corpus"
        );
    }

    for row in &corpus {
        let inputs = email_inputs(&row[0]);

        assert_eq!(
            email_domain_block::is_blocked(&store, &inputs),
            boolean(&row[1]),
            "block?({:?})",
            row[0]
        );
        assert_eq!(
            email_domain_block::requires_approval(&store, &inputs),
            boolean(&row[2]),
            "requires_approval?({:?})",
            row[0]
        );
    }
}

#[test]
fn the_two_models_fail_in_opposite_directions() {
    let blocks = block_store();
    let email = email_store();

    for domain in ["a b.com", "a@b@c.com", "user@bl/ocked.com"] {
        assert!(
            email_domain_block::is_blocked(&email, &[domain]),
            "{domain:?} should fail closed for signup"
        );
        assert_eq!(
            domain_block::rule_for(&blocks, Some(domain)),
            None,
            "{domain:?} should fail open for federation"
        );
    }
}

#[test]
fn every_severity_maps_onto_the_policy_set() {
    for severity in [Severity::Silence, Severity::Suspend, Severity::Noop] {
        let block = DomainBlock::new("a.test", severity);
        let policies = block.policies();

        match severity {
            Severity::Suspend => assert_eq!(policies, [Policy::Suspend]),
            Severity::Silence => assert_eq!(policies, [Policy::Silence]),
            Severity::Noop => assert!(policies.is_empty()),
        }
    }
}

#[test]
fn the_blank_guards_are_redundant_but_correct() {
    let store = block_store();

    let whitespace: Vec<char> = (0u32..=0x10FFFF)
        .filter_map(char::from_u32)
        .filter(|c| c.is_whitespace())
        .collect();

    assert!(whitespace.len() > 20, "the whitespace sweep collapsed");

    for character in whitespace {
        for subject in [
            character.to_string(),
            format!("{character}{character}"),
            format!("{character} "),
            format!(" {character}"),
        ] {
            assert!(subject.chars().all(char::is_whitespace));

            assert_eq!(
                domain_block::rule_for(&store, Some(&subject)),
                None,
                "rule_for({subject:?}) — U+{:04X}",
                character as u32
            );
            assert!(
                !domain_validator::is_compliant(&subject),
                "compliant?({subject:?}) — U+{:04X}",
                character as u32
            );

            let stripped = subject.trim_matches(|c: char| c.is_ascii_whitespace() || c == '\0');
            if let Ok(host) = mastodon::vendor::addressable_host::normalized_host(stripped) {
                assert!(
                    domain_variants(&host).is_empty(),
                    "U+{:04X} normalized to {host:?}, which is looked up",
                    character as u32
                );
            }
        }
    }
}

#[test]
fn variant_lengths_strictly_decrease_across_the_corpus() {
    for row in rows("domain_variants.tsv") {
        let variants = domain_variants(&row[0]);

        for pair in variants.windows(2) {
            assert!(
                pair[0].chars().count() > pair[1].chars().count(),
                "{:?}: {:?} does not exceed {:?}",
                row[0],
                pair[0],
                pair[1]
            );
        }
    }
}
