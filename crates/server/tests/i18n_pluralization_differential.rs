use std::collections::HashMap;

use mastodon::vendor::i18n_pluralization;

const COUNTS: [i64; 34] = [
    0, 1, 2, 3, 4, 5, 6, 9, 10, 11, 12, 13, 14, 15, 19, 20, 21, 22, 25, 26, 31, 100, 101, 102, 103,
    111, 112, 119, 120, 121, 199, 200, 1000, 1001,
];

#[test]
fn every_locale_and_count_matches_the_rails_i18n_rules() {
    let oracle: HashMap<String, Vec<String>> =
        serde_json::from_str(include_str!("fixtures/i18n_pluralization.json"))
            .expect("fixture parses");

    assert_eq!(oracle.len(), 97);
    for (locale, wanted) in &oracle {
        assert_eq!(wanted.len(), COUNTS.len(), "locale {locale}");
        for (index, count) in COUNTS.iter().enumerate() {
            assert_eq!(
                i18n_pluralization::key(locale, *count),
                wanted[index],
                "locale {locale} count {count}"
            );
        }
    }
}
