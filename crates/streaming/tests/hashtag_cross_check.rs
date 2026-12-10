use mastodon_core::hashtag_normalizer::normalize as rails_normalize;
use mastodon_streaming::utils::normalize_hashtag as streaming_normalize;

const CASES: &[&str] = &[
    "Ｓｙｎｔｈｗａｖｅ",
    "ｼｰｻｲﾄﾞﾗｲﾅｰ",
    "BLÅHAJ",
    "#foo",
    "a·b",
    "a\u{30fb}b",
    "a\u{e47}b",
    "\u{915}\u{93e}",
    "a\u{2160}b",
    "a\u{2460}b",
    "a\u{bc}b",
    "日本語",
    "café",
    "under_score",
    "with-punctuation!",
    "a\u{200c}b",
    "123",
    "",
];

#[test]
fn streaming_and_rails_normalizers_agree() {
    let mut disagreements = Vec::new();

    for input in CASES {
        let streaming = streaming_normalize(input);
        let rails = rails_normalize(input);

        if streaming != rails {
            disagreements.push(format!(
                "  {input:?}\n    streaming: {streaming:?}\n    rails:     {rails:?}"
            ));
        }
    }

    assert!(
        disagreements.is_empty(),
        "{} case(s) would produce mismatched channel names:\n{}",
        disagreements.len(),
        disagreements.join("\n")
    );
}

#[test]
fn the_channel_names_they_build_are_identical() {
    for input in CASES {
        assert_eq!(
            format!("timeline:hashtag:{}", streaming_normalize(input)),
            format!("timeline:hashtag:{}", rails_normalize(input)),
            "channel mismatch for {input:?}"
        );
    }
}
