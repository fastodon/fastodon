use mastodon::vendor::posix;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

#[test]
fn every_range_endpoint_matches_ruby() {
    let path = format!("{FIXTURES}posix_classes.tsv");
    let body = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{path}: {error} — regenerate the fixtures"));

    let mut counts = [0usize; 3];

    for line in body.lines().skip(1).filter(|line| !line.is_empty()) {
        let fields: Vec<&str> = line.split('\t').collect();
        assert_eq!(fields.len(), 3, "malformed row {line:?}");

        let codepoint: u32 = fields[1].parse().expect("a codepoint");
        let expected = match fields[2] {
            "true" => true,
            "false" => false,
            other => panic!("expected a boolean, got {other:?}"),
        };

        let Some(character) = char::from_u32(codepoint) else {
            panic!("U+{codepoint:04X} is not a scalar value; the generator should have skipped it")
        };

        let (index, actual) = match fields[0] {
            "word" => (0, posix::is_word(character)),
            "alpha" => (1, posix::is_alpha(character)),
            "alnum" => (2, posix::is_alnum(character)),
            other => panic!("unknown class {other:?}"),
        };

        counts[index] += 1;

        assert_eq!(
            actual, expected,
            "[[:{}:]] on U+{codepoint:04X} {character:?}",
            fields[0]
        );
    }

    assert!(counts[0] > 3000, "word endpoints: {}", counts[0]);
    assert!(counts[1] > 2800, "alpha endpoints: {}", counts[1]);
    assert!(counts[2] > 3000, "alnum endpoints: {}", counts[2]);
}

#[test]
fn the_three_classes_differ_where_they_should() {
    assert!(posix::is_word('_'));
    assert!(!posix::is_alpha('_'));
    assert!(!posix::is_alnum('_'));

    assert!(posix::is_word('5') && posix::is_alnum('5') && !posix::is_alpha('5'));

    assert!(posix::is_word('\u{200c}'));
    assert!(!posix::is_alpha('\u{200c}') && !posix::is_alnum('\u{200c}'));
}

#[test]
fn the_rust_lookalikes_are_still_wrong() {
    let word_like = regex::Regex::new(r"^[\p{L}\p{M}\p{Nd}\p{Pc}]$").unwrap();
    let alpha_like = regex::Regex::new(r"^\p{Alphabetic}$").unwrap();

    for character in ['\u{200c}', '\u{200d}', 'Ⅰ', 'ᛮ'] {
        assert!(posix::is_word(character));
        assert!(
            !word_like.is_match(&character.to_string()),
            "{character:?}: the derivation caught up; revisit posix.rs"
        );
    }

    for character in ['\u{088f}', '\u{0c5c}'] {
        assert!(posix::is_alpha(character));
        assert!(
            !alpha_like.is_match(&character.to_string()),
            "{character:?}"
        );
    }

    for character in ['²', '³', '¹', '¼', '½', '¾', '①'] {
        assert!(!posix::is_alnum(character), "{character:?}");
        assert!(character.is_alphanumeric(), "{character:?}");
    }
}
