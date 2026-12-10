use crate::support::corpus::boolean;
use mastodon::models::account_statuses_cleanup_policy::{
    self as policy, Action, CleanupPolicy, Error, ALLOWED_MIN_STATUS_AGE, EARLY_SEARCH_CUTOFF,
    EXCEPTION_BOOLS, EXCEPTION_THRESHOLDS,
};
use mastodon::support::snowflake;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

fn rows(name: &str) -> Vec<Vec<String>> {
    crate::support::corpus::tsv(&format!("{FIXTURES}{name}"))
        .into_iter()
        .skip(1)
        .collect()
}

fn optional_i32(cell: &str) -> Option<i32> {
    match cell {
        "<nil>" => None,
        other => Some(other.parse().expect("an integer")),
    }
}

#[test]
fn the_constants_match_ruby() {
    let corpus = rows("cleanup_policy_constants.tsv");
    let get = |key: &str| -> String {
        corpus
            .iter()
            .find(|row| row[0] == key)
            .unwrap_or_else(|| panic!("no {key} row"))[1]
            .clone()
    };

    assert_eq!(
        get("allowed_min_status_age"),
        ALLOWED_MIN_STATUS_AGE
            .iter()
            .map(i64::to_string)
            .collect::<Vec<_>>()
            .join(",")
    );
    assert_eq!(get("exception_bools"), EXCEPTION_BOOLS.join(","));
    assert_eq!(get("exception_thresholds"), EXCEPTION_THRESHOLDS.join(","));
    assert_eq!(get("early_search_cutoff"), EARLY_SEARCH_CUTOFF.to_string());
}

#[test]
fn snowflake_ids_match_ruby() {
    for row in rows("cleanup_policy_snowflake.tsv") {
        let seconds: i64 = row[0].parse().expect("seconds");
        let expected: i64 = row[1].parse().expect("an id");

        assert_eq!(
            snowflake::id_at_seconds(seconds),
            expected,
            "id_at({seconds})"
        );
    }
}

#[test]
fn min_status_age_validation_matches_ruby() {
    let corpus = rows("cleanup_policy_age.tsv");
    assert!(corpus.len() > 12, "corpus shrank to {}", corpus.len());

    for row in &corpus {
        if row[0] == "<nil>" {
            assert!(!boolean(&row[1]), "a nil min_status_age should be invalid");
            continue;
        }

        let subject = CleanupPolicy {
            min_status_age: row[0].parse().expect("an age"),
            ..CleanupPolicy::default()
        };

        let valid = !subject
            .validate(true)
            .contains(&Error::MinStatusAgeNotAllowed);

        assert_eq!(valid, boolean(&row[1]), "min_status_age {}", row[0]);
    }
}

#[test]
fn threshold_validation_matches_ruby() {
    let corpus = rows("cleanup_policy_thresholds.tsv");
    assert_eq!(corpus.len(), 25, "the sweep is no longer exhaustive");

    for row in &corpus {
        let subject = CleanupPolicy {
            min_favs: optional_i32(&row[0]),
            min_reblogs: optional_i32(&row[1]),
            ..CleanupPolicy::default()
        };
        let errors = subject.validate(true);

        assert_eq!(
            !errors.contains(&Error::MinFavsTooSmall),
            boolean(&row[2]),
            "min_favs {}",
            row[0]
        );
        assert_eq!(
            !errors.contains(&Error::MinReblogsTooSmall),
            boolean(&row[3]),
            "min_reblogs {}",
            row[1]
        );
    }
}

#[test]
fn account_validation_matches_ruby() {
    for row in rows("cleanup_policy_account.tsv") {
        let is_local = row[0] == "local";
        let valid = !CleanupPolicy::default()
            .validate(is_local)
            .contains(&Error::AccountNotLocal);

        assert_eq!(valid, boolean(&row[1]), "account {}", row[0]);
    }
}

#[test]
fn cache_reset_matches_ruby() {
    let corpus = rows("cleanup_policy_reset.tsv");
    assert!(corpus.len() > 30, "corpus shrank to {}", corpus.len());

    let mut resets = 0;

    for row in &corpus {
        let (attribute, from, to) = (&row[0], &row[1], &row[2]);
        let expected = boolean(&row[3]);

        let actual = if EXCEPTION_BOOLS.contains(&attribute.as_str()) {
            let change = if to.ends_with("(noop)") {
                None
            } else {
                Some((boolean(from), boolean(to)))
            };

            policy::requires_cache_reset(&[change], &[])
        } else {
            let old = optional_i32(from);
            let new = optional_i32(to);
            let change = if old == new { None } else { Some((old, new)) };

            policy::requires_cache_reset(&[], &[change])
        };

        assert_eq!(actual, expected, "{attribute}: {from} -> {to}");

        if expected {
            resets += 1;
        }
    }

    assert!(resets >= 8, "only {resets} rows reset; the corpus is weak");
}

#[test]
fn invalidate_last_inspected_matches_ruby() {
    let corpus = rows("cleanup_policy_invalidate.tsv");
    assert!(corpus.len() > 40, "corpus shrank to {}", corpus.len());

    const ACCOUNT: i64 = 7;
    let mut recorded_count = 0;

    for row in &corpus {
        let last_inspected = match row[0].as_str() {
            "<nil>" => None,
            other => Some(other.parse::<i64>().expect("an id")),
        };
        let status_id: i64 = row[1].parse().expect("an id");
        let status_account = if row[2] == "same" {
            ACCOUNT
        } else {
            ACCOUNT + 999
        };
        let action = Action::from_name(&row[3]);

        let subject = CleanupPolicy {
            account_id: ACCOUNT,
            keep_self_fav: boolean(&row[4]),
            keep_self_bookmark: boolean(&row[5]),
            keep_pinned: boolean(&row[6]),
            ..CleanupPolicy::default()
        };

        let recorded =
            subject.invalidate_last_inspected(last_inspected, status_id, status_account, action);

        let context = format!(
            "last={} status={} account={} action={} flags={}/{}/{}",
            row[0], row[1], row[2], row[3], row[4], row[5], row[6]
        );

        let after = match recorded.or(last_inspected) {
            Some(value) => value.to_string(),
            None => "<nil>".to_string(),
        };
        assert_eq!(after, row[7], "stored value — {context}");

        assert_eq!(
            recorded.is_some(),
            boolean(&row[8]),
            "whether it recorded — {context}"
        );

        if recorded.is_some() {
            recorded_count += 1;
        }
    }

    assert!(
        recorded_count > 10,
        "only {recorded_count} rows recorded; the corpus is weak"
    );
}

#[test]
fn an_equal_status_id_still_records() {
    let subject = CleanupPolicy {
        account_id: 7,
        ..CleanupPolicy::default()
    };

    assert_eq!(
        subject.invalidate_last_inspected(Some(200), 200, 7, Action::Unfav),
        Some(200)
    );
    assert_eq!(
        subject.invalidate_last_inspected(Some(200), 201, 7, Action::Unfav),
        None
    );
}

#[test]
fn each_action_reads_its_own_flag() {
    let only = |fav, bookmark, pinned| CleanupPolicy {
        account_id: 7,
        keep_self_fav: fav,
        keep_self_bookmark: bookmark,
        keep_pinned: pinned,
        ..CleanupPolicy::default()
    };

    for (action, flags) in [
        (Action::Unfav, (true, false, false)),
        (Action::Unbookmark, (false, true, false)),
        (Action::Unpin, (false, false, true)),
    ] {
        let (fav, bookmark, pinned) = flags;

        assert_eq!(
            only(fav, bookmark, pinned).invalidate_last_inspected(Some(200), 100, 7, action),
            Some(100),
            "{action:?} with only its own flag set"
        );
        assert_eq!(
            only(!fav, !bookmark, !pinned).invalidate_last_inspected(Some(200), 100, 7, action),
            None,
            "{action:?} with every other flag set"
        );
    }
}

#[test]
fn the_reset_corpus_covers_both_answers() {
    let corpus = rows("cleanup_policy_reset.tsv");

    assert!(corpus.iter().any(|row| boolean(&row[3])));
    assert!(corpus.iter().any(|row| !boolean(&row[3])));

    assert!(corpus
        .iter()
        .any(|row| row[1] == "1" && row[2] == "2" && boolean(&row[3])));
    assert!(corpus
        .iter()
        .any(|row| row[1] == "1" && row[2] == "<nil>" && boolean(&row[3])));
}
