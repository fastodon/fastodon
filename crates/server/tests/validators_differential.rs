use crate::support::corpus::{boolean, unescape};
use mastodon::validators::{
    self, follow_limit, grapheme_count, language, poll_expiration, poll_options, reaction,
    status_length, status_pin, url, user_email, vote,
};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

fn all_rows(name: &str) -> Vec<Vec<String>> {
    crate::support::corpus::tsv_with(&format!("{FIXTURES}{name}"), unescape)
}

fn rows(name: &str) -> Vec<Vec<String>> {
    all_rows(name)
        .into_iter()
        .skip_while(|row| row[0].starts_with('#'))
        .skip(1)
        .collect()
}

#[test]
fn grapheme_counts_match_ruby() {
    let corpus = rows("graphemes.tsv");
    assert!(corpus.len() > 40, "corpus shrank to {}", corpus.len());

    let mut multi_codepoint = 0;

    for row in &corpus {
        let bytes: Vec<u8> = (0..row[0].len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&row[0][i..i + 2], 16).expect("hex"))
            .collect();
        let text = String::from_utf8(bytes).expect("the corpus is UTF-8");

        let expected: usize = row[1].parse().expect("a count");
        let chars: usize = row[2].parse().expect("a char count");

        assert_eq!(
            grapheme_count(&text),
            expected,
            "grapheme count of {text:?}"
        );

        if chars > expected {
            multi_codepoint += 1;
        }
    }

    assert!(
        multi_codepoint > 15,
        "only {multi_codepoint} cases have multi-codepoint clusters"
    );
}

#[test]
fn status_length_matches_ruby() {
    let header = all_rows("validator_status_length.tsv");
    assert_eq!(header[0][0], "# max_chars");
    assert_eq!(
        header[0][1].parse::<usize>().expect("a number"),
        status_length::MAX_CHARS
    );
    assert_eq!(header[1][1], status_length::URL_PLACEHOLDER);

    let corpus = rows("validator_status_length.tsv");
    assert!(corpus.len() > 100, "corpus shrank to {}", corpus.len());

    let mut rewritten = 0;
    let mut too_long = 0;

    for row in &corpus {
        let (text, spoiler, expected_countable, expected_length, expected_too_long) =
            (&row[0], &row[1], &row[2], &row[3], boolean(&row[4]));

        assert_eq!(
            &status_length::countable_text(text),
            expected_countable,
            "countable_text of {text:?}"
        );

        let combined = status_length::combined_text(spoiler, text);
        assert_eq!(
            grapheme_count(&combined).to_string(),
            *expected_length,
            "length of {text:?} with spoiler {spoiler:?}"
        );

        assert_eq!(
            status_length::is_too_long(spoiler, text),
            expected_too_long,
            "too_long? for {text:?} with spoiler {spoiler:?}"
        );

        if expected_countable != text {
            rewritten += 1;
        }
        if expected_too_long {
            too_long += 1;
        }
    }

    assert!(rewritten > 20, "only {rewritten} rows were rewritten");
    assert!(too_long > 10, "only {too_long} rows were too long");
}

#[test]
fn poll_options_match_ruby() {
    let header = all_rows("validator_poll_options.tsv");
    assert_eq!(
        header[0][1].parse::<usize>().expect("a number"),
        poll_options::MAX_OPTIONS
    );
    assert_eq!(
        header[1][1].parse::<usize>().expect("a number"),
        poll_options::MAX_OPTION_CHARS
    );

    for row in rows("validator_poll_options.tsv") {
        let options: Vec<String> = if row[0].is_empty() {
            Vec::new()
        } else {
            row[0]
                .split('|')
                .map(|entry| match entry.split_once("...(") {
                    Some((prefix, rest)) => {
                        let count: usize =
                            rest.trim_end_matches(')').parse().expect("a cluster count");
                        let cluster: String = if prefix.starts_with('a') {
                            "a".into()
                        } else {
                            "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}".into()
                        };
                        cluster.repeat(count)
                    }
                    None => entry.to_owned(),
                })
                .collect()
        };

        assert_eq!(
            options.len().to_string(),
            row[1],
            "rebuilt option count for {:?}",
            row[0]
        );

        let errors = poll_options::validate(&options);

        assert_eq!(
            errors.is_empty(),
            boolean(&row[2]),
            "validity of {:?}",
            row[0]
        );
        assert_eq!(
            errors.len().to_string(),
            row[3],
            "error count for {:?} (got {errors:?})",
            row[0]
        );
    }
}

#[test]
fn poll_expiration_matches_ruby() {
    let header = all_rows("validator_poll_expiration.tsv");
    assert_eq!(
        header[0][1].parse::<i64>().expect("a number"),
        poll_expiration::MAX_EXPIRATION
    );
    assert_eq!(
        header[1][1].parse::<i64>().expect("a number"),
        poll_expiration::MIN_EXPIRATION
    );

    let now = 1_000_000_000i64;

    for row in rows("validator_poll_expiration.tsv") {
        let expires_at = match row[1].as_str() {
            "<nil>" => None,
            other => Some(now + other.parse::<i64>().expect("a delta")),
        };

        let errors = poll_expiration::validate(expires_at, now);

        assert_eq!(
            errors.is_empty(),
            boolean(&row[2]),
            "expiry {:?} delta={} (got {errors:?})",
            row[0],
            row[1]
        );
    }
}

#[test]
fn a_calendar_month_can_exceed_the_duration_limit() {
    let now = 1_000_000_000i64;
    const THIRTY_ONE_DAYS: i64 = 31 * 86_400;

    const { assert!(THIRTY_ONE_DAYS > poll_expiration::MAX_EXPIRATION) };
    assert_eq!(
        poll_expiration::validate(Some(now + THIRTY_ONE_DAYS), now),
        [poll_expiration::Error::DurationTooLong]
    );
    assert!(poll_expiration::validate(Some(now + poll_expiration::MAX_EXPIRATION), now).is_empty());
}

#[test]
fn url_validation_matches_ruby() {
    let corpus = rows("validator_url.tsv");
    assert!(corpus.len() > 15, "corpus shrank to {}", corpus.len());

    assert!(corpus.iter().any(|row| boolean(&row[1])));
    assert!(corpus.iter().any(|row| !boolean(&row[1])));

    for row in &corpus {
        assert_eq!(
            url::is_compliant(&row[0]),
            boolean(&row[1]),
            "URLValidator on {:?}",
            row[0]
        );
    }
}

#[test]
fn language_validation_matches_ruby() {
    let path = format!("{FIXTURES}search_locales.txt");
    let body = std::fs::read_to_string(&path).expect("the locale list exists");
    let supported: Vec<&str> = body.lines().filter(|line| !line.is_empty()).collect();

    assert!(supported.len() > 100, "the locale list shrank");

    assert!(
        supported.iter().all(|locale| !locale.is_empty()),
        "an empty locale would make the blank guard load-bearing"
    );

    for row in rows("validator_language.tsv") {
        let input = &row[0];
        let expected = boolean(&row[1]);

        let actual = if input == "<nil>" {
            language::is_valid::<&str>(None, None, &supported)
        } else if let Some(list) = input
            .strip_prefix("<array:")
            .and_then(|r| r.strip_suffix('>'))
        {
            let entries: Vec<&str> = if list.is_empty() {
                Vec::new()
            } else {
                list.split(',').collect()
            };
            language::is_valid(Some(&entries), None, &supported)
        } else {
            language::is_valid::<&str>(None, Some(input), &supported)
        };

        assert_eq!(actual, expected, "LanguageValidator on {input:?}");
    }
}

#[test]
fn user_email_configuration_matches_ruby() {
    let corpus = all_rows("validator_user_email.tsv");
    assert!(corpus.len() > 100, "corpus shrank to {}", corpus.len());

    assert!(corpus.iter().any(|row| boolean(&row[3])));
    assert!(corpus.iter().any(|row| !boolean(&row[3])));
    assert!(corpus.iter().any(|row| boolean(&row[4])));
    assert!(corpus.iter().any(|row| !boolean(&row[4])));

    for row in &corpus {
        let email = &row[0];
        assert_eq!(
            user_email::not_allowed_through_configuration(email, &row[1]),
            boolean(&row[3]),
            "not_allowed_through_configuration({email:?}, {:?})",
            row[1]
        );
        assert_eq!(
            user_email::disallowed_through_configuration(email, &row[2]),
            boolean(&row[4]),
            "disallowed_through_configuration({email:?}, {:?})",
            row[2]
        );
    }
}

#[test]
fn user_email_validate_composition() {
    use user_email::Error;

    assert!(user_email::validate(true, Some("user@example.com"), true, "", "", true).is_empty());
    assert!(user_email::validate(false, None, true, "", "", true).is_empty());
    assert!(user_email::validate(false, Some("   "), true, "", "", true).is_empty());

    assert_eq!(
        user_email::validate(false, Some("user@example.com"), true, "", "", false),
        vec![Error::Blocked]
    );
    assert_eq!(
        user_email::validate(
            false,
            Some("user@example.com"),
            false,
            "",
            "example.com",
            false
        ),
        vec![Error::Blocked]
    );
    assert_eq!(
        user_email::validate(
            false,
            Some("user@evil.com"),
            false,
            "example.com",
            "",
            false
        ),
        vec![Error::Blocked]
    );

    assert_eq!(
        user_email::validate(false, Some("user@ok.com"), false, "", "", true),
        vec![Error::Taken]
    );
    assert_eq!(
        user_email::validate(false, Some("user@example.com"), true, "", "", true),
        vec![Error::Blocked, Error::Taken]
    );
    assert!(user_email::validate(false, Some("user@ok.com"), false, "", "", false).is_empty());
}

#[test]
fn the_url_validator_rejects_an_uppercase_scheme() {
    assert!(!url::is_compliant("HTTPS://example.com"));
    assert!(url::is_compliant("https://example.com"));
}

#[test]
fn profile_field_labels_match_ruby() {
    let field = |name: &str, value: &str| (name.to_owned(), value.to_owned());

    assert!(validators::profile_fields_have_labels(&[]));
    assert!(validators::profile_fields_have_labels(&[field("n", "v")]));
    assert!(!validators::profile_fields_have_labels(&[field("", "v")]));
    assert!(validators::profile_fields_have_labels(&[field("", "")]));
    assert!(!validators::profile_fields_have_labels(&[
        field("n", "v"),
        field(" ", "v")
    ]));
}

#[test]
fn follow_limit_arithmetic_matches_ruby() {
    let corpus = rows("validator_follow_limit.tsv");
    assert!(corpus.len() > 3000, "corpus shrank to {}", corpus.len());

    let mut saw_ratio_branch = false;
    let mut saw_reached = false;
    let mut saw_unmasked_round = false;
    let mut saw_beyond_i64 = false;

    for row in &corpus {
        let following: i64 = row[0].parse().unwrap();
        let followers: i64 = row[1].parse().unwrap();
        let limit: i64 = row[2].parse().unwrap();
        let ratio: f64 = row[3].parse().unwrap();
        let expected_lfa: i128 = row[4].parse().unwrap();
        let expected_reached = boolean(&row[5]);

        let lfa = follow_limit::limit_for_account(following, followers, limit, ratio);
        assert_eq!(
            lfa, expected_lfa,
            "limit_for_account(following={following}, followers={followers}, limit={limit}, ratio={ratio})"
        );

        let reached = follow_limit::limit_reached(following, followers, limit, ratio);
        assert_eq!(
            reached, expected_reached,
            "limit_reached(following={following}, followers={followers}, limit={limit}, ratio={ratio})"
        );

        if following >= limit {
            saw_ratio_branch = true;
            if expected_lfa > i128::from(limit) {
                saw_unmasked_round = true;
            }
        }
        if expected_lfa > i128::from(i64::MAX) {
            saw_beyond_i64 = true;
        }
        if reached {
            saw_reached = true;
        }
    }

    assert!(saw_ratio_branch, "no row took the followers*ratio branch");
    assert!(saw_reached, "no row reached the limit");
    assert!(
        saw_unmasked_round,
        "no row let round(followers*ratio) exceed the floor — the round is untested"
    );
    assert!(
        saw_beyond_i64,
        "no row pushed limit_for_account beyond i64::MAX — the i128 path is untested"
    );
}

#[test]
fn follow_limit_is_exact_beyond_i64_like_rubys_bignum() {
    assert_eq!(
        follow_limit::limit_for_account(7500, i64::MAX, 7500, 1.1),
        10_145_709_240_540_254_208_i128
    );
    assert!(!follow_limit::limit_reached(i64::MAX, i64::MAX, 7500, 1.1));
    assert!(!follow_limit::is_rejected(
        Some(true),
        i64::MAX,
        i64::MAX,
        7500,
        1.1
    ));
}

#[test]
fn follow_limit_rounds_half_away_from_zero_like_ruby() {
    assert_eq!(follow_limit::limit_for_account(0, 5, 0, 0.5), 3);
    assert_eq!(follow_limit::limit_for_account(0, 3, 0, 0.5), 2);
    assert_eq!(follow_limit::limit_for_account(0, 45, 0, 1.1), 50);
    assert_eq!(follow_limit::limit_for_account(0, 5, 0, 1.5), 8);
    assert_eq!(follow_limit::DEFAULT_LIMIT, 7_500);
    assert_eq!(follow_limit::DEFAULT_RATIO, 1.1);
}

#[test]
fn follow_limit_gate_matches_ruby() {
    let header = all_rows("validator_follow_limit_gate.tsv");
    assert_eq!(header[0][0], "# limit");
    assert_eq!(
        header[0][1].parse::<i64>().unwrap(),
        follow_limit::DEFAULT_LIMIT
    );
    assert_eq!(
        header[1][1].parse::<f64>().unwrap(),
        follow_limit::DEFAULT_RATIO
    );
    let limit = follow_limit::DEFAULT_LIMIT;
    let ratio = follow_limit::DEFAULT_RATIO;

    let mut saw_rejected = false;
    for row in rows("validator_follow_limit_gate.tsv") {
        let account_local = match row[1].as_str() {
            "<nil>" => None,
            other => Some(boolean(other)),
        };
        let following: i64 = row[2].parse().unwrap_or(0);
        let followers: i64 = row[3].parse().unwrap_or(0);
        let expected_no_error = boolean(&row[4]);

        let rejected = follow_limit::is_rejected(account_local, following, followers, limit, ratio);
        assert_eq!(
            !rejected, expected_no_error,
            "follow-limit gate: {}",
            row[0]
        );
        if rejected {
            saw_rejected = true;
        }
    }
    assert!(saw_rejected, "no gate row was rejected");
}

#[test]
fn status_pin_matches_ruby() {
    let header = all_rows("validator_status_pin.tsv");
    assert_eq!(header[0][0], "# pin_limit");
    assert_eq!(header[0][1].parse::<i64>().unwrap(), status_pin::PIN_LIMIT);

    let msg = |slug: &str| {
        header
            .iter()
            .find(|r| r[0] == format!("# msg_{slug}"))
            .unwrap_or_else(|| panic!("no # msg_{slug} in the fixture header"))[1]
            .clone()
    };
    let (m_reblog, m_ownership, m_direct, m_limit) =
        (msg("reblog"), msg("ownership"), msg("direct"), msg("limit"));
    let render = |e: &status_pin::Error| match e {
        status_pin::Error::Reblog => m_reblog.clone(),
        status_pin::Error::Ownership => m_ownership.clone(),
        status_pin::Error::Direct => m_direct.clone(),
        status_pin::Error::Limit => m_limit.clone(),
    };

    let mut nonempty = 0;
    for row in rows("validator_status_pin.tsv") {
        let got = status_pin::validate(
            boolean(&row[0]),
            row[1].parse().unwrap(),
            row[2].parse().unwrap(),
            boolean(&row[3]),
            row[4].parse().unwrap(),
            boolean(&row[5]),
        );
        let rendered = got.iter().map(render).collect::<Vec<_>>().join("\u{1f}");
        assert_eq!(rendered, row[6], "status_pin row {row:?}");
        if !got.is_empty() {
            nonempty += 1;
        }
    }
    assert!(nonempty > 4, "too few error-producing rows: {nonempty}");
}

#[test]
fn vote_matches_ruby() {
    let header = all_rows("validator_vote.tsv");
    let msg = |slug: &str| {
        header
            .iter()
            .find(|r| r[0] == format!("# msg_{slug}"))
            .unwrap_or_else(|| panic!("no # msg_{slug} in the fixture header"))[1]
            .clone()
    };
    let (m_expired, m_invalid, m_self, m_already) = (
        msg("expired"),
        msg("invalid_choice"),
        msg("self_vote"),
        msg("already_voted"),
    );
    let render = |e: &vote::Error| match e {
        vote::Error::Expired => m_expired.clone(),
        vote::Error::InvalidChoice => m_invalid.clone(),
        vote::Error::SelfVote => m_self.clone(),
        vote::Error::AlreadyVoted => m_already.clone(),
    };

    let mut saw_invalid = false;
    let mut saw_valid_choice = false;
    for row in rows("validator_vote.tsv") {
        let choice: i64 = row[1].parse().unwrap();
        let options_size: i64 = row[2].parse().unwrap();
        let got = vote::validate(
            boolean(&row[0]),
            Some(choice),
            options_size,
            row[3].parse().unwrap(),
            row[4].parse().unwrap(),
            boolean(&row[5]),
        );
        let rendered = got.iter().map(render).collect::<Vec<_>>().join("\u{1f}");
        assert_eq!(rendered, row[6], "vote row {row:?}");

        if got.contains(&vote::Error::InvalidChoice) {
            saw_invalid = true;
        }
        if (0..options_size).contains(&choice) {
            saw_valid_choice = true;
        }
    }
    assert!(saw_invalid, "no row had an invalid choice");
    assert!(saw_valid_choice, "no row had a valid choice");
}

#[test]
fn vote_treats_an_unresolved_choice_as_invalid_not_a_crash() {
    assert_eq!(
        vote::validate(false, None, 3, 1, 2, false),
        vec![vote::Error::InvalidChoice]
    );
    assert_eq!(
        vote::validate(false, None, 3, 1, 1, false),
        vec![vote::Error::InvalidChoice, vote::Error::SelfVote]
    );
}

#[test]
fn reaction_validator_matches_ruby() {
    let emojis = all_rows("reaction_supported_emojis.txt");
    assert!(
        emojis.len() > 5000,
        "emoji table shrank to {}",
        emojis.len()
    );
    let fixture_set: std::collections::HashSet<&str> =
        emojis.iter().map(|row| row[0].as_str()).collect();
    let crate_set: std::collections::HashSet<&str> =
        mastodon::validators::reaction_emoji_data::SUPPORTED_EMOJIS
            .iter()
            .copied()
            .collect();
    assert_eq!(
        crate_set, fixture_set,
        "the generated emoji table and the fixture have drifted"
    );

    let oracle = all_rows("reaction_validator.tsv");
    assert!(oracle.len() > 5, "oracle corpus shrank to {}", oracle.len());

    let mut saw_true = false;
    let mut saw_false = false;
    let mut read = 0;
    for row in &oracle {
        let name = &row[0];
        let expected = boolean(&row[1]);
        assert_eq!(
            reaction::is_unicode_emoji(name),
            expected,
            "is_unicode_emoji({name:?})"
        );
        if expected {
            saw_true = true;
        } else {
            saw_false = true;
        }
        read += 1;
    }
    assert_eq!(read, oracle.len(), "every oracle row must be read");
    assert!(saw_true, "no oracle row was a recognised emoji");
    assert!(saw_false, "no oracle row was unrecognised");

    use reaction::Error;

    let blank_names: [Option<&str>; 2] = [None, Some("   ")];
    let present_names: [&str; 2] = ["🐮", "not an emoji"];
    let bools = [false, true];
    let counts = [reaction::LIMIT - 1, reaction::LIMIT, reaction::LIMIT + 1];

    let mut rows_checked = 0;

    for name in blank_names {
        for &custom_emoji_present in &bools {
            for &is_new_reaction in &bools {
                for &count in &counts {
                    assert!(
                        reaction::validate(name, custom_emoji_present, is_new_reaction, count)
                            .is_empty(),
                        "blank name {name:?} must add no errors regardless of other facts"
                    );
                    rows_checked += 1;
                }
            }
        }
    }

    for name in present_names {
        for &custom_emoji_present in &bools {
            for &is_new_reaction in &bools {
                for &count in &counts {
                    let unrecognized = !custom_emoji_present && !reaction::is_unicode_emoji(name);
                    let limit_reached = is_new_reaction && count >= reaction::LIMIT;

                    let mut expected = Vec::new();
                    if unrecognized {
                        expected.push(Error::UnrecognizedEmoji);
                    }
                    if limit_reached {
                        expected.push(Error::LimitReached);
                    }

                    assert_eq!(
                        reaction::validate(
                            Some(name),
                            custom_emoji_present,
                            is_new_reaction,
                            count
                        ),
                        expected,
                        "name={name:?} custom_emoji_present={custom_emoji_present} \
                         is_new_reaction={is_new_reaction} count={count}"
                    );
                    rows_checked += 1;
                }
            }
        }
    }

    assert_eq!(
        rows_checked,
        blank_names.len() * bools.len() * bools.len() * counts.len()
            + present_names.len() * bools.len() * bools.len() * counts.len(),
        "the full truth table must be read"
    );
}
