use crate::support::corpus::{boolean, unescape};
use mastodon::models::tag::{self, Tag};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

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

#[test]
fn normalization_and_validation_match_ruby() {
    let corpus = rows("tag_names.tsv");
    assert!(corpus.len() > 50, "corpus shrank to {}", corpus.len());

    let mut valid = 0;

    for row in &corpus {
        let (input, expected_name, expected_display) = (&row[0], &row[1], &row[2]);

        assert_eq!(
            &tag::normalize_name(input),
            expected_name,
            "normalize name {input:?}"
        );
        assert_eq!(
            &tag::normalize_display_name(input),
            expected_display,
            "normalize display_name {input:?}"
        );

        assert_eq!(
            tag::matches_name_pattern(input),
            boolean(&row[5]),
            "HASHTAG_NAME_RE on {input:?}"
        );

        let subject = Tag::new(expected_name.clone());
        let name_valid = subject.validate().is_empty();

        assert_eq!(name_valid, boolean(&row[3]), "name validity of {input:?}");

        if name_valid {
            valid += 1;
        }

        let with_display = Tag {
            name: "valid".into(),
            display_name: Some(expected_display.clone()),
            ..Tag::default()
        };

        assert_eq!(
            with_display.validate().is_empty(),
            boolean(&row[4]),
            "display_name validity of {input:?}"
        );
    }

    assert!(valid > 25, "only {valid} valid names; the corpus is weak");
}

#[test]
fn display_name_and_formatted_name_match_ruby() {
    for row in rows("tag_display.tsv") {
        let subject = Tag {
            name: tag::normalize_name(&row[0]),
            display_name: match row[1].as_str() {
                "<nil>" => None,
                other => Some(tag::normalize_display_name(other)),
            },
            ..Tag::default()
        };

        assert_eq!(
            subject.display_name(),
            row[2],
            "display_name for {:?}",
            row[0]
        );
        assert_eq!(subject.formatted_name(), row[3], "formatted_name");
        assert_eq!(subject.to_param(), row[4], "to_param");
    }
}

#[test]
fn boolean_defaults_match_ruby() {
    let header = raw_rows("tag_booleans.tsv")[0].clone();
    assert_eq!(header[0], "# trendable_by_default");
    let trendable_by_default = boolean(&header[1]);

    let cell = |value: &str| match value {
        "<nil>" => None,
        other => Some(boolean(other)),
    };

    let corpus = rows("tag_booleans.tsv");
    assert_eq!(corpus.len(), 27, "the sweep is no longer exhaustive");

    for row in &corpus {
        let subject = Tag {
            name: "x".into(),
            usable: cell(&row[0]),
            listable: cell(&row[1]),
            trendable: cell(&row[2]),
            ..Tag::default()
        };

        assert_eq!(subject.is_usable(), boolean(&row[3]), "usable {:?}", row[0]);
        assert_eq!(
            subject.is_listable(),
            boolean(&row[4]),
            "listable {:?}",
            row[1]
        );
        assert_eq!(
            subject.is_trendable(trendable_by_default),
            boolean(&row[5]),
            "trendable {:?}",
            row[2]
        );
    }
}

#[test]
fn casecmp_matches_ruby_and_is_not_casecmp_p() {
    let corpus = rows("tag_name_change.tsv");
    let mut differed = 0;

    for row in &corpus {
        let (was, now) = (&row[0], &row[1]);
        let simple = boolean(&row[2]);
        let full = boolean(&row[3]);

        assert_eq!(
            tag::casecmp_equal(was, now),
            simple,
            "casecmp {was:?} {now:?}"
        );

        if simple != full {
            differed += 1;
            assert!(!tag::casecmp_equal(was, now));
        }
    }

    assert!(differed >= 4, "only {differed} rows distinguish the two");
}

#[test]
fn display_name_change_validation_matches_ruby() {
    for row in rows("tag_display_matches.tsv") {
        let (name, display, normalized) = (&row[0], &row[1], &row[2]);

        assert_eq!(&tag::normalize_name(display), normalized);

        let subject = Tag {
            name: name.clone(),
            display_name: Some(display.clone()),
            ..Tag::default()
        };

        assert_eq!(
            subject.validate_display_name_change().is_none(),
            boolean(&row[3]),
            "display_name_matches_name? for {name:?} / {display:?}"
        );
    }
}

#[test]
fn the_posix_word_class_reaches_tag_names() {
    assert!(tag::matches_name_pattern("a\u{200c}"));
    assert!(tag::matches_name_pattern("\u{200c}a"));
    assert!(tag::matches_name_pattern("Ⅰ"));
}
