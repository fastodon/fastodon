use crate::support::corpus::{boolean, unhex_text};
use mastodon::models::poll::{LoadedOption, Poll};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

fn rows(name: &str) -> Vec<Vec<String>> {
    crate::support::corpus::tsv(&format!("{FIXTURES}{name}"))
        .into_iter()
        .skip(1)
        .collect()
}

fn opt_time(cell: &str) -> Option<f64> {
    if cell == "<nil>" {
        None
    } else {
        Some(cell.parse().expect("time float"))
    }
}

fn int_list(cell: &str) -> Vec<i64> {
    if cell.is_empty() {
        Vec::new()
    } else {
        cell.split(',').map(|n| n.parse().expect("int")).collect()
    }
}

fn str_list(cell: &str) -> Vec<String> {
    if cell.is_empty() {
        Vec::new()
    } else {
        cell.split(',').map(str::to_owned).collect()
    }
}

fn poll(remote: bool, options: Vec<String>, cached_tallies: Vec<i64>) -> Poll {
    Poll {
        account_id: 1,
        options,
        cached_tallies,
        votes_count: 0,
        voters_count: None,
        hide_totals: false,
        multiple: false,
        remote,
        expires_at: None,
        created_at: 0.0,
        last_fetched_at: None,
    }
}

#[test]
fn expiry_matches_ruby() {
    for row in rows("poll_expiry.tsv") {
        let expires_at = opt_time(&row[0]);
        let created_at: f64 = row[1].parse().expect("created_at");
        let now: f64 = row[2].parse().expect("now");
        let hide_totals = boolean(&row[3]);

        let mut p = poll(false, vec!["a".into(), "b".into()], vec![1, 2]);
        p.expires_at = expires_at;
        p.created_at = created_at;
        p.hide_totals = hide_totals;

        assert_eq!(p.expires(), boolean(&row[4]), "expires? {row:?}");
        assert_eq!(p.expired(now), boolean(&row[5]), "expired? {row:?}");
        let expires_in = if row[6] == "<nil>" {
            None
        } else {
            Some(row[6].parse::<i64>().expect("expires_in"))
        };
        assert_eq!(p.expires_in(), expires_in, "expires_in {row:?}");
        assert_eq!(
            p.show_totals_now(now),
            boolean(&row[7]),
            "show_totals_now {row:?}"
        );
    }
}

#[test]
fn loaded_options_matches_ruby() {
    for row in rows("poll_loaded_options.tsv") {
        let options = str_list(&row[0]);
        let tallies = int_list(&row[1]);
        let hide_totals = boolean(&row[2]);
        let expires_at = opt_time(&row[3]);
        let now: f64 = row[4].parse().expect("now");

        let mut p = poll(false, options, tallies);
        p.hide_totals = hide_totals;
        p.expires_at = expires_at;
        p.created_at = now - 1000.0;

        let expected: Vec<LoadedOption> = row[5]
            .split('|')
            .map(|entry| {
                let mut parts = entry.splitn(3, ':');
                let id = parts.next().unwrap().to_string();
                let title = unhex_text(parts.next().unwrap());
                let votes = parts.next().unwrap();
                LoadedOption {
                    id,
                    title,
                    votes_count: if votes == "<nil>" {
                        None
                    } else {
                        Some(votes.parse().unwrap())
                    },
                }
            })
            .collect();

        assert_eq!(p.loaded_options(now), expected, "loaded_options {row:?}");
    }
}

#[test]
fn possibly_stale_matches_ruby() {
    for row in rows("poll_possibly_stale.tsv") {
        let remote = boolean(&row[0]);
        let last_fetched_at = opt_time(&row[1]);
        let expires_at = opt_time(&row[2]);
        let now: f64 = row[3].parse().expect("now");

        let mut p = poll(remote, vec!["a".into(), "b".into()], vec![]);
        p.last_fetched_at = last_fetched_at;
        p.expires_at = expires_at;
        p.created_at = now - 7200.0;

        assert_eq!(
            p.possibly_stale(now),
            boolean(&row[4]),
            "possibly_stale {row:?}"
        );
    }
}

#[test]
fn voted_matches_ruby() {
    for row in rows("poll_voted.tsv") {
        let account_id: i64 = row[0].parse().unwrap();
        let viewer_id: i64 = row[1].parse().unwrap();
        let has_vote = boolean(&row[2]);

        let mut p = poll(false, vec!["a".into(), "b".into()], vec![]);
        p.account_id = account_id;

        assert_eq!(
            p.voted(viewer_id, has_vote),
            boolean(&row[3]),
            "voted {row:?}"
        );
    }
}

#[test]
fn prepare_options_matches_ruby() {
    for row in rows("poll_prepare_options.tsv") {
        let input: Vec<String> = if row[0].is_empty() {
            Vec::new()
        } else {
            row[0].split('|').map(unhex_text).collect()
        };
        let expected: Vec<String> = if row[1].is_empty() {
            Vec::new()
        } else {
            row[1].split('|').map(unhex_text).collect()
        };

        let mut p = poll(false, input, vec![]);
        p.prepare_options();
        assert_eq!(p.options, expected, "prepare_options {row:?}");
    }
}

#[test]
fn prepare_tallies_matches_ruby() {
    for row in rows("poll_prepare_tallies.tsv") {
        let options = str_list(&row[0]);
        let input_tallies = int_list(&row[1]);
        let expected_tallies = int_list(&row[2]);
        let expected_votes: i64 = row[3].parse().unwrap();

        let mut p = poll(false, options, input_tallies);
        p.votes_count = 99;
        p.prepare_votes_count();
        p.prepare_cached_tallies();

        assert_eq!(p.cached_tallies, expected_tallies, "tallies {row:?}");
        assert_eq!(p.votes_count, expected_votes, "votes_count {row:?}");
    }
}

#[test]
fn reset_votes_matches_ruby() {
    for row in rows("poll_reset_votes.tsv") {
        let options = str_list(&row[0]);
        let expected_tallies = int_list(&row[1]);
        let expected_votes: i64 = row[2].parse().unwrap();
        let expected_voters: i64 = row[3].parse().unwrap();

        let mut p = poll(false, options, vec![3, 4, 5]);
        p.votes_count = 12;
        p.voters_count = Some(7);
        p.reset_votes();

        assert_eq!(p.cached_tallies, expected_tallies, "reset tallies {row:?}");
        assert_eq!(p.votes_count, expected_votes, "reset votes {row:?}");
        assert_eq!(
            p.voters_count,
            Some(expected_voters),
            "reset voters {row:?}"
        );
    }
}
