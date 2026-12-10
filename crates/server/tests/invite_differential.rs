use crate::support::corpus::unhex_text;
use mastodon::models::invite::{
    bypass_approval, is_available, is_comment_valid, valid_for_use, ELIGIBLE_CODE_CHARACTERS,
    EXPIRATION_DURATIONS_SECONDS, HOMOGLYPHS, MAX_USES_COUNTS, VALID_CODE_CHARACTERS,
};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

fn rows(name: &str) -> Vec<Vec<String>> {
    crate::support::corpus::tsv_commented(&format!("{FIXTURES}{name}"))
}

fn fixture_chars(name: &str) -> (usize, Vec<char>) {
    let rows = rows("invite_code_characters.tsv");
    let row = rows
        .iter()
        .find(|row| row[0] == name)
        .unwrap_or_else(|| panic!("fixture row for {name} should exist"));
    let length: usize = row[1].parse().expect("length cell is an integer");
    let chars = unhex_text(&row[2])
        .split(',')
        .map(|s| s.chars().next().unwrap())
        .collect();
    (length, chars)
}

#[test]
fn eligible_code_characters_matches_ruby() {
    let (length, chars) = fixture_chars("ELIGIBLE_CODE_CHARACTERS");
    assert_eq!(length, 62);
    assert_eq!(chars, ELIGIBLE_CODE_CHARACTERS.to_vec());
}

#[test]
fn homoglyphs_matches_ruby() {
    let (length, chars) = fixture_chars("HOMOGLYPHS");
    assert_eq!(length, 5);
    assert_eq!(chars, HOMOGLYPHS.to_vec());
}

#[test]
fn valid_code_characters_matches_ruby_arrays_minus_operator() {
    let (length, chars) = fixture_chars("VALID_CODE_CHARACTERS");
    assert_eq!(length, 57);
    assert_eq!(chars, VALID_CODE_CHARACTERS.to_vec());

    let (_, eligible) = fixture_chars("ELIGIBLE_CODE_CHARACTERS");
    let (_, homoglyphs) = fixture_chars("HOMOGLYPHS");
    let expected: Vec<char> = eligible
        .into_iter()
        .filter(|c| !homoglyphs.contains(c))
        .collect();
    assert_eq!(chars, expected);
}

#[test]
fn expiration_durations_are_the_documented_second_counts() {
    assert_eq!(
        EXPIRATION_DURATIONS_SECONDS,
        [1_800, 3_600, 21_600, 43_200, 86_400, 604_800]
    );
}

#[test]
fn max_uses_counts_matches_ruby() {
    assert_eq!(MAX_USES_COUNTS, [1, 5, 10, 25, 50, 100]);
}

#[test]
fn comment_length_boundary() {
    assert!(is_comment_valid(None));
    assert!(is_comment_valid(Some("")));
    assert!(is_comment_valid(Some(&"a".repeat(420))));
    assert!(!is_comment_valid(Some(&"a".repeat(421))));
}

#[test]
fn comment_length_counts_codepoints_not_grapheme_clusters() {
    let combining = "e\u{0301}";
    assert_eq!(combining.chars().count(), 2);

    let just_at_limit = combining.repeat(210);
    assert_eq!(just_at_limit.chars().count(), 420);
    assert!(is_comment_valid(Some(&just_at_limit)));

    let one_over = format!("{just_at_limit}x");
    assert_eq!(one_over.chars().count(), 421);
    assert!(!is_comment_valid(Some(&one_over)));
}

#[test]
fn is_available_nil_case() {
    assert!(is_available(None, 0));
    assert!(is_available(None, i64::MAX));
}

#[test]
fn is_available_boundary_around_now() {
    let now = 1_700_000_000_i64;
    assert!(!is_available(Some(now - 1), now));
    assert!(is_available(Some(now), now));
    assert!(is_available(Some(now + 1), now));
}

#[test]
fn valid_for_use_full_truth_table() {
    let max_uses_cases: [(Option<i64>, i64, bool); 4] = [
        (None, 0, true),
        (Some(10), 5, true),
        (Some(10), 10, false),
        (Some(10), 11, false),
    ];

    for (max_uses, uses, uses_available) in max_uses_cases {
        for expired in [false, true] {
            for user_functional in [None, Some(false), Some(true)] {
                let expected = uses_available && !expired && user_functional.unwrap_or(false);
                let actual = valid_for_use(max_uses, uses, expired, user_functional);
                assert_eq!(
                    actual, expected,
                    "max_uses={max_uses:?} uses={uses} expired={expired} user_functional={user_functional:?}"
                );
            }
        }
    }
}

#[test]
fn valid_for_use_representative_cases() {
    assert!(valid_for_use(None, 0, false, Some(true)));
    assert!(valid_for_use(Some(5), 4, false, Some(true)));

    assert!(!valid_for_use(Some(5), 5, false, Some(true)));
    assert!(!valid_for_use(None, 0, true, Some(true)));
    assert!(!valid_for_use(None, 0, false, Some(false)));
    assert!(!valid_for_use(None, 0, false, None));
}

#[test]
fn bypass_approval_truth_table() {
    use mastodon::models::user_role::Privilege;
    assert!(!bypass_approval(None));
    assert!(!bypass_approval(Some(Privilege::InviteUsers.bit())));
    assert!(bypass_approval(Some(Privilege::InviteBypassApproval.bit())));
    assert!(bypass_approval(Some(Privilege::Administrator.bit())));
}
