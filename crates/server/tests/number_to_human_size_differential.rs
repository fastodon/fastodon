use mastodon::vendor::number_helper::{
    number_to_human_size_for_locale, storage_options_for_locale,
};

const FIXTURE: &str = include_str!("fixtures/number_to_human_size.tsv");

#[test]
fn every_locale_and_size_matches_active_support() {
    let mut compared = 0;
    for line in FIXTURE.lines().filter(|line| !line.is_empty()) {
        let mut fields = line.split('\t');
        let locale = fields.next().expect("a locale column");
        let number: i64 = fields
            .next()
            .expect("a number column")
            .parse()
            .expect("an i64 number");
        let expected = fields.next().expect("a rendering column");
        let actual = number_to_human_size_for_locale(number, locale)
            .unwrap_or_else(|| panic!("{locale} is missing from the storage unit table"));

        assert_eq!(actual, expected, "{locale}/{number}");
        compared += 1;
    }
    assert!(compared > 4_000, "compared only {compared} renderings");
}

#[test]
fn the_byte_unit_pluralizes_per_locale() {
    let english = storage_options_for_locale("en").expect("en is present");
    assert_eq!(english.byte.len(), 2);
    assert_eq!(number_to_human_size_for_locale(1, "en").unwrap(), "1 Byte");
    assert_eq!(number_to_human_size_for_locale(2, "en").unwrap(), "2 Bytes");

    assert_eq!(number_to_human_size_for_locale(1, "ru").unwrap(), "1 байт");
    assert_eq!(number_to_human_size_for_locale(2, "ru").unwrap(), "2 байта");
    assert_eq!(number_to_human_size_for_locale(5, "ru").unwrap(), "5 байт");

    assert_eq!(number_to_human_size_for_locale(1, "an").unwrap(), "1 Byte");
    assert_eq!(
        number_to_human_size_for_locale(0, "sr-Latn").unwrap(),
        "0 бајтова"
    );
}

#[test]
fn units_above_the_locale_table_fall_back_to_english() {
    let afrikaans = storage_options_for_locale("af").expect("af is present");
    assert_eq!(afrikaans.units[0], "kG");
    assert_eq!(afrikaans.units[4], "PB");
    assert_eq!(
        number_to_human_size_for_locale(1_125_899_906_842_624, "af").unwrap(),
        "1 PB"
    );
}

#[test]
fn the_exponent_saturates_at_zettabytes() {
    assert_eq!(
        number_to_human_size_for_locale(i64::MAX, "en").unwrap(),
        "8 EB"
    );
    assert_eq!(number_to_human_size_for_locale(0, "en").unwrap(), "0 Bytes");
    assert_eq!(
        number_to_human_size_for_locale(-2048, "en").unwrap(),
        "-2 KB"
    );
}
