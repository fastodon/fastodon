use crate::support::corpus::unhex_text;
use mastodon::app::lib::hashtag_normalizer::fold;

const FIXTURE: &str = include_str!("fixtures/ascii_folding.tsv");

#[test]
fn every_ascii_folding_mapping_matches_ruby() {
    let mut checked = 0;

    for line in FIXTURE.lines().filter(|line| !line.starts_with('#')) {
        let (input, expected) = line.split_once('\t').expect("two fixture columns");
        assert_eq!(fold(&unhex_text(input)), unhex_text(expected));
        checked += 1;
    }

    assert_eq!(
        checked, 185,
        "fixture must cover all 181 mappings plus edges"
    );
}
