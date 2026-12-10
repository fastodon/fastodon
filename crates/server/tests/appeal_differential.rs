use crate::support::corpus::{boolean, unescape_lenient};
use mastodon::{models::account_warning, models::account_warning::Action, models::appeal};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

fn rows(name: &str) -> Vec<Vec<String>> {
    crate::support::corpus::tsv_with(&format!("{FIXTURES}{name}"), unescape_lenient)
        .into_iter()
        .skip(1)
        .collect()
}

fn now() -> i64 {
    rows("appeal_now.tsv")[0][0]
        .parse()
        .expect("now is an integer")
}

#[test]
fn constants_and_action_enum_match_ruby() {
    let corpus = rows("appeal_constants.tsv");
    let get = |key: &str| {
        corpus
            .iter()
            .find(|row| row[0] == key)
            .unwrap_or_else(|| panic!("no {key}"))[1]
            .clone()
    };

    assert_eq!(
        get("appeal_window_seconds"),
        account_warning::APPEAL_WINDOW_SECONDS.to_string()
    );
    assert_eq!(
        get("text_length_limit"),
        appeal::TEXT_LENGTH_LIMIT.to_string()
    );

    for (name, action) in [
        ("none", Action::None),
        ("disable", Action::Disable),
        (
            "mark_statuses_as_sensitive",
            Action::MarkStatusesAsSensitive,
        ),
        ("delete_statuses", Action::DeleteStatuses),
        ("sensitive", Action::Sensitive),
        ("silence", Action::Silence),
        ("suspend", Action::Suspend),
    ] {
        assert_eq!(
            get(&format!("action_{name}")),
            action.as_i32().to_string(),
            "{name}"
        );
    }
}

#[test]
fn appeal_eligibility_matches_ruby() {
    let now = now();
    for row in rows("appeal_eligible.tsv") {
        let offset: i64 = row[0].parse().unwrap();
        let created_at = now - offset;
        assert_eq!(
            account_warning::appeal_eligible(created_at, now),
            boolean(&row[1]),
            "appeal_eligible created {offset}s ago"
        );
        assert_eq!(
            appeal::too_late(created_at, now),
            !boolean(&row[1]),
            "too_late created {offset}s ago"
        );
    }
}

#[test]
fn overruled_matches_ruby() {
    for row in rows("appeal_overruled.tsv") {
        let overruled_at = (row[0] == "set").then_some(1);
        assert_eq!(
            account_warning::overruled(overruled_at),
            boolean(&row[1]),
            "{row:?}"
        );
    }
}

#[test]
fn appeal_state_matches_ruby() {
    for row in rows("appeal_state.tsv") {
        let approved_at = (row[0] == "set").then_some(1);
        let rejected_at = (row[1] == "set").then_some(1);
        assert_eq!(
            appeal::approved(approved_at),
            boolean(&row[2]),
            "approved {row:?}"
        );
        assert_eq!(
            appeal::rejected(rejected_at),
            boolean(&row[3]),
            "rejected {row:?}"
        );
        assert_eq!(
            appeal::pending(approved_at, rejected_at),
            boolean(&row[4]),
            "pending {row:?}"
        );
    }
}

#[test]
fn text_normalisation_matches_ruby() {
    for row in rows("appeal_normalize_text.tsv") {
        let input = match row[0].as_str() {
            "<nil>" => None,
            "<blank>" => Some(""),
            other => Some(other),
        };
        assert_eq!(
            account_warning::normalize_text(input),
            row[1],
            "normalize {:?}",
            row[0]
        );
    }
}
