use mastodon::models::status::{QuotePolicy, Visibility};
use mastodon::policies::status_policy::{StatusFilterFacts, StatusPolicyFacts};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

const AUTHOR_ID: i64 = 1;

fn rows(name: &str) -> Vec<Vec<String>> {
    crate::support::corpus::tsv(&format!("{FIXTURES}{name}"))
        .into_iter()
        .skip(1)
        .collect()
}

fn flag(value: &str) -> bool {
    match value {
        "true" => true,
        "false" => false,
        other => panic!("not a bool: {other}"),
    }
}

fn account_id(kind: &str) -> Option<i64> {
    match kind {
        "nil" => None,
        "self" => Some(AUTHOR_ID),
        "other" => Some(2),
        other => panic!("unknown account kind: {other}"),
    }
}

fn visibility(name: &str) -> Visibility {
    Visibility::from_name(name).unwrap_or_else(|| panic!("unknown visibility: {name}"))
}

#[test]
fn status_policy_matches_ruby() {
    let corpus = rows("status_policy.tsv");
    assert_eq!(corpus.len(), 882, "status_policy corpus changed size");

    for row in &corpus {
        let [account, vis, mention, following, author_blocks_current, current_blocks_author, domain, quote_denied, unavailable, show, quote, reblog, favourite, destroy, update] =
            &row[..]
        else {
            panic!("status_policy row has {} columns", row.len());
        };

        let has_domain = domain != "none";
        let author_domain_blocks_current = domain == "block";

        let facts = StatusPolicyFacts {
            author_unavailable: flag(unavailable),
            visibility: visibility(vis),
            author_id: AUTHOR_ID,
            current_account_id: account_id(account),
            current_account_has_domain: has_domain,
            mentions_current: flag(mention),
            current_follows_author: flag(following),
            author_blocks_current: flag(author_blocks_current),
            author_domain_blocks_current,
            current_blocks_author: flag(current_blocks_author),
        };

        let quote_policy = if flag(quote_denied) {
            QuotePolicy::Denied
        } else {
            QuotePolicy::Automatic
        };

        let context = || format!("{account}/{vis} row {row:?}");
        assert_eq!(facts.show(), flag(show), "show {}", context());
        assert_eq!(
            facts.quote(quote_policy),
            flag(quote),
            "quote {}",
            context()
        );
        assert_eq!(facts.reblog(), flag(reblog), "reblog {}", context());
        assert_eq!(
            facts.favourite(),
            flag(favourite),
            "favourite {}",
            context()
        );
        assert_eq!(facts.destroy(), flag(destroy), "destroy {}", context());
        assert_eq!(facts.destroy(), flag(update), "update {}", context());
    }
}

#[test]
fn status_filter_matches_ruby() {
    let corpus = rows("status_filter.tsv");
    assert_eq!(corpus.len(), 192, "status_filter corpus changed size");

    for row in &corpus {
        let [viewer, unavailable, viewer_blocks_author, viewer_domain_blocks_author, viewer_mutes_author, author_silenced, viewer_follows_author, filtered, filter_state] =
            &row[..]
        else {
            panic!("status_filter row has {} columns", row.len());
        };

        let policy = StatusPolicyFacts {
            author_unavailable: flag(unavailable),
            visibility: Visibility::Public,
            author_id: AUTHOR_ID,
            current_account_id: account_id(viewer),
            current_account_has_domain: true,
            mentions_current: false,
            current_follows_author: flag(viewer_follows_author),
            author_blocks_current: false,
            author_domain_blocks_current: false,
            current_blocks_author: flag(viewer_blocks_author),
        };

        let facts = StatusFilterFacts {
            policy: &policy,
            author_silenced: flag(author_silenced),
            viewer_domain_blocks_author: flag(viewer_domain_blocks_author),
            viewer_mutes_author: flag(viewer_mutes_author),
        };

        let context = || format!("{viewer} row {row:?}");
        assert_eq!(facts.filtered(), flag(filtered), "filtered {}", context());

        let expected_state = if filter_state == "nil" {
            None
        } else {
            Some(filter_state.as_str())
        };
        assert_eq!(
            facts.filter_state_for_quote(),
            expected_state,
            "filter_state {}",
            context()
        );
    }
}
