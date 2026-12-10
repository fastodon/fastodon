use crate::support::corpus::{boolean, unescape};
use mastodon::models::custom_filter::{self, Action, CachedFilter, Keyword, Status};
use mastodon::vendor::case_folding;
use mastodon::vendor::posix;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

fn rows(name: &str) -> Vec<Vec<String>> {
    crate::support::corpus::tsv_with(&format!("{FIXTURES}{name}"), unescape)
        .into_iter()
        .skip(1)
        .collect()
}

#[test]
fn the_case_fold_expansions_match_ruby() {
    let corpus = rows("case_fold_expansions.tsv");
    let mut table: std::collections::HashMap<&str, Vec<char>> = std::collections::HashMap::new();
    for (character, folded) in
        case_folding::mappings().filter(|(_, folded)| folded.chars().count() > 1)
    {
        table.entry(folded).or_default().push(character);
    }

    assert_eq!(corpus.len(), table.len(), "expansion count drifted");

    for row in &corpus {
        let (fold, sources) = (&row[0], &row[1]);

        let expected: Vec<char> = sources
            .split(' ')
            .map(|s| s.chars().next().expect("a source character"))
            .collect();

        let mut expected_sorted = expected.clone();
        expected_sorted.sort_unstable();

        assert_eq!(
            table.get(fold.as_str()),
            Some(&expected_sorted),
            "sources folding to {fold:?}"
        );

        for source in expected {
            assert_eq!(case_folding::fold_char(source), *fold, "fold of {source:?}");
        }
    }
}

#[test]
fn word_classification_matches_ruby_across_the_corpus() {
    for character in ['a', '1', '_', 'é', 'ё', '日', 'ß', '\u{300}', '々', '𝔞'] {
        assert!(posix::is_word(character), "{character:?}");
    }
    for character in ['-', ' ', '·', '\u{200b}', '.', '#', '/', '\t'] {
        assert!(!posix::is_word(character), "{character:?}");
    }
}

#[test]
fn keyword_matching_matches_ruby() {
    let corpus = rows("custom_filter_match.tsv");
    assert!(corpus.len() > 8000, "corpus shrank to {}", corpus.len());

    let mut matched = 0;
    let mut reported_other_than_keyword = 0;

    for row in &corpus {
        let keyword = Keyword::new(row[0].clone(), boolean(&row[1]));
        let text = &row[2];
        let expected_matched = boolean(&row[3]);

        let found = keyword.find(text);

        assert_eq!(
            found.is_some(),
            expected_matched,
            "{:?} (whole_word={}) against {:?}",
            row[0],
            row[1],
            text
        );

        if let Some(found) = found {
            matched += 1;

            if found.text != row[0] {
                reported_other_than_keyword += 1;
            }

            assert_eq!(
                found.text, row[4],
                "match.to_s for {:?} (whole_word={}) against {:?}",
                row[0], row[1], text
            );
            assert_eq!(
                found.start.to_string(),
                row[5],
                "match.begin for {:?} (whole_word={}) against {:?}",
                row[0],
                row[1],
                text
            );
        }
    }

    assert_eq!(matched, 423, "the number of matching rows drifted");
    assert_eq!(
        reported_other_than_keyword, 89,
        "the case-folding and casing rows drifted"
    );
}

#[test]
fn the_naive_folding_approach_is_wrong_in_both_directions() {
    let loose = |keyword: &str, text: &str| Keyword::new(keyword, false).matches(text);

    assert!(loose("ss", "straße"));
    assert!(loose("ß", "STRASSE"));

    assert!(!loose("s", "ß"));
    assert!(!loose("sß", "ßs"));

    assert!(case_folding::case_fold("ß").contains(&case_folding::case_fold("s")));
    assert!(case_folding::case_fold("ßs").contains(&case_folding::case_fold("sß")));
}

#[test]
fn keyword_unions_match_ruby() {
    let corpus = rows("custom_filter_union.tsv");
    assert!(corpus.len() > 60, "corpus shrank to {}", corpus.len());

    for row in &corpus {
        let keywords: Vec<Keyword> = row[1]
            .split(' ')
            .map(|entry| {
                let (keyword, whole_word) =
                    entry.rsplit_once(':').expect("a keyword:whole_word pair");

                Keyword::new(keyword, boolean(whole_word))
            })
            .collect();

        let text = &row[2];

        let found = keywords
            .iter()
            .filter_map(|keyword| keyword.find(text))
            .min_by_key(|found| found.start);

        assert_eq!(
            found.is_some(),
            boolean(&row[3]),
            "union {:?} against {:?}",
            row[1],
            text
        );

        if let Some(found) = found {
            assert_eq!(found.text, row[4], "union {:?} against {:?}", row[1], text);
        }
    }
}

#[test]
fn the_action_integers_match_the_rails_enum() {
    let corpus = rows("custom_filter_actions.tsv");
    assert_eq!(corpus.len(), 3, "an action was added or removed");

    for row in &corpus {
        let action = Action::from_name(&row[0]).expect("a known action");
        let expected: i32 = row[1].parse().expect("an integer cell");

        assert_eq!(action.as_i32(), expected, "{} stores {expected}", row[0]);
        assert_eq!(Action::from_i32(expected), Some(action));
    }
}

#[test]
fn irreversible_matches_ruby() {
    let corpus = rows("custom_filter_irreversible.tsv");
    assert!(corpus.len() > 15, "corpus shrank to {}", corpus.len());

    for row in &corpus {
        let input = match row[0].as_str() {
            "<nil>" => None,
            "<true>" => Some("true"),
            "<false>" => Some("false"),
            other => Some(other),
        };

        let action = custom_filter::irreversible_to_action(input);

        assert_eq!(action.name(), row[1], "irreversible = {:?}", row[0]);
        assert_eq!(
            action == Action::Hide,
            boolean(&row[2]),
            "irreversible? after {:?}",
            row[0]
        );
    }
}

#[test]
fn context_normalization_and_validation_match_ruby() {
    let corpus = rows("custom_filter_context.tsv");
    assert!(corpus.len() > 12, "corpus shrank to {}", corpus.len());

    for row in &corpus {
        let input: Vec<&str> = if row[0].is_empty() {
            Vec::new()
        } else {
            row[0].split('|').collect()
        };

        let normalized = custom_filter::normalize_context(&input);

        assert_eq!(normalized.join("|"), row[1], "normalizing {:?}", row[0]);
        assert_eq!(
            custom_filter::is_context_valid(&normalized),
            boolean(&row[2]),
            "validating {:?}",
            row[0]
        );
    }
}

#[test]
fn expires_in_matches_ruby() {
    let corpus = rows("custom_filter_expires_in.tsv");
    assert!(corpus.len() > 9, "corpus shrank to {}", corpus.len());

    let now = 1_000_000_000i64;
    let offset = |label: &str| -> Option<i64> {
        Some(match label {
            "<nil>" => return None,
            "10m" => now + 600,
            "30m" => now + 1800,
            "31m" => now + 1860,
            "1h" => now + 3600,
            "6h" => now + 21_600,
            "12h" => now + 43_200,
            "1d" => now + 86_400,
            "1w" => now + 604_800,
            "2w" => now + 1_209_600,
            "-1h" => now - 3600,
            other => panic!("unknown offset {other:?}"),
        })
    };

    for row in &corpus {
        let filter = CachedFilter {
            id: 1,
            title: "t".into(),
            action: Action::Warn,
            context: vec!["home".into()],
            expires_at: offset(&row[0]),
            keywords: Vec::new(),
            status_ids: Vec::new(),
        };

        let expected = match row[1].as_str() {
            "<nil>" => None,
            other => Some(other.parse::<i64>().expect("seconds")),
        };

        assert_eq!(
            filter.expires_in(now),
            expected,
            "expires_in for {:?}",
            row[0]
        );
    }
}

#[test]
fn an_expired_filter_still_reports_a_duration() {
    let now = 1_000_000_000i64;

    let filter = CachedFilter {
        id: 1,
        title: "t".into(),
        action: Action::Warn,
        context: vec!["home".into()],
        expires_at: Some(now - 3600),
        keywords: Vec::new(),
        status_ids: Vec::new(),
    };

    assert_eq!(filter.expires_in(now), Some(1800));
    assert!(filter.is_expired(now));
}

#[test]
fn title_validation_matches_ruby() {
    let corpus = rows("custom_filter_title.tsv");
    assert!(corpus.len() >= 11, "corpus shrank to {}", corpus.len());

    for row in &corpus {
        let character = row[0].chars().next().expect("a character cell");
        let count: usize = row[1].parse().expect("a count");
        let title: String = std::iter::repeat_n(character, count).collect();

        assert_eq!(
            custom_filter::is_title_valid(&title),
            boolean(&row[2]),
            "title of {count} x {character:?}"
        );
    }
}

#[test]
fn the_title_limit_counts_characters() {
    assert!(custom_filter::is_title_valid(&"é".repeat(256)));
    assert!(!custom_filter::is_title_valid(&"é".repeat(257)));
    assert!(custom_filter::is_title_valid(&"日".repeat(256)));
}

fn filter_with(keywords: Vec<Keyword>, status_ids: Vec<i64>) -> CachedFilter {
    CachedFilter {
        id: 7,
        title: "t".into(),
        action: Action::Hide,
        context: vec!["home".into()],
        expires_at: None,
        keywords,
        status_ids,
    }
}

#[test]
fn apply_cached_filters_reports_the_matched_text() {
    let filters = vec![filter_with(vec![Keyword::new("cat", true)], Vec::new())];

    let status = Status {
        id: 1,
        reblog_of_id: None,
        searchable_text: "a Cat sat".into(),
    };

    let results = custom_filter::apply_cached_filters(&filters, &status);

    assert_eq!(results.len(), 1);
    assert_eq!(results[0].filter_id, 7);
    assert_eq!(results[0].keyword_matches, ["Cat"]);
    assert!(results[0].status_matches.is_empty());
}

#[test]
fn a_status_id_match_needs_no_keyword() {
    let filters = vec![filter_with(Vec::new(), vec![42])];

    let status = Status {
        id: 42,
        reblog_of_id: None,
        searchable_text: "nothing relevant".into(),
    };

    let results = custom_filter::apply_cached_filters(&filters, &status);

    assert_eq!(results.len(), 1);
    assert_eq!(results[0].status_matches, [42]);
}

#[test]
fn a_reblog_matches_through_its_original() {
    let filters = vec![filter_with(Vec::new(), vec![99])];

    let status = Status {
        id: 5,
        reblog_of_id: Some(99),
        searchable_text: String::new(),
    };

    assert_eq!(
        custom_filter::apply_cached_filters(&filters, &status)[0].status_matches,
        [99]
    );
}

#[test]
fn the_leftmost_keyword_is_the_one_reported() {
    let status = Status {
        id: 1,
        reblog_of_id: None,
        searchable_text: "a dog then a cat".into(),
    };

    for keywords in [
        vec![Keyword::new("cat", true), Keyword::new("dog", true)],
        vec![Keyword::new("dog", true), Keyword::new("cat", true)],
    ] {
        let filters = vec![filter_with(keywords, Vec::new())];
        let results = custom_filter::apply_cached_filters(&filters, &status);

        assert_eq!(results[0].keyword_matches, ["dog"]);
    }
}

#[test]
fn a_filter_matching_nothing_is_dropped() {
    let filters = vec![filter_with(vec![Keyword::new("dog", true)], vec![42])];

    let status = Status {
        id: 1,
        reblog_of_id: None,
        searchable_text: "a cat".into(),
    };

    assert!(custom_filter::apply_cached_filters(&filters, &status).is_empty());
}

#[test]
fn an_empty_keyword_match_does_not_produce_a_result() {
    let filters = vec![filter_with(vec![Keyword::new("", false)], Vec::new())];

    let status = Status {
        id: 1,
        reblog_of_id: None,
        searchable_text: "anything at all".into(),
    };

    assert!(custom_filter::apply_cached_filters(&filters, &status).is_empty());
}
