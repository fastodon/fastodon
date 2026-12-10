use crate::support::corpus::unhex_text;
use mastodon::app::lib::emoji_formatter::{format, CustomEmoji, Options};
use mastodon::app::lib::text_formatter::SafeHtml;

fn emojis() -> Vec<CustomEmoji> {
    [
        "blobcat",
        "thinking",
        "a",
        "b1",
        "_under",
        "long_shortcode_name",
    ]
    .iter()
    .map(|s| CustomEmoji {
        shortcode: (*s).to_string(),
        original_url: format!("https://cdn.example/emoji/{s}.png"),
        static_url: format!("https://cdn.example/emoji/{s}_static.png"),
    })
    .collect()
}

fn options_for(label: &str) -> Options {
    match label {
        "default" | "no_emojis" => Options::default(),
        "animate" => Options {
            animate: true,
            ..Default::default()
        },
        "style" => Options {
            style: Some("width: 2em".into()),
            ..Default::default()
        },
        "raw_shortcode" => Options {
            raw_shortcode: true,
            ..Default::default()
        },
        other => panic!("unknown option set {other}"),
    }
}

fn mentions_invisible(html: &str) -> bool {
    html.contains("invisible")
}

#[test]
fn emoji_formatter_matches_ruby_except_for_deviation_11() {
    let fixture = include_str!("fixtures/emoji_formatter.tsv");
    let emojis = emojis();

    let mut checked = 0usize;
    let mut substituted = 0usize;
    let mut deviations = 0usize;
    let mut failures = Vec::new();

    for line in fixture.lines() {
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let mut columns = line.split('\t');
        let html = unhex_text(columns.next().expect("html column"));
        let label = columns.next().expect("options column");
        let expected = unhex_text(columns.next().expect("result column"));

        assert!(
            !expected.starts_with('!'),
            "fixture should contain no upstream errors, got {expected} for {html:?}"
        );

        let list: &[CustomEmoji] = if label == "no_emojis" { &[] } else { &emojis };
        let actual = format(&SafeHtml::from(html.clone()), list, &options_for(label)).into_string();

        if actual != expected {
            let permitted = mentions_invisible(&html)
                && expected.matches("<img").count() + expected.matches("<span translate").count()
                    > actual.matches("<img").count() + actual.matches("<span translate").count();
            if permitted {
                deviations += 1;
            } else {
                failures.push(format!(
                    "html {html:?} [{label}]\n  ruby: {expected:?}\n  rust: {actual:?}"
                ));
            }
        }
        checked += 1;
        if actual.contains("<img") || actual.contains("<span translate") {
            substituted += 1;
        }
    }

    assert!(
        failures.is_empty(),
        "{} of {checked} cases diverged beyond deviation 11:\n{}",
        failures.len(),
        failures
            .iter()
            .take(20)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );

    assert!(
        checked >= 1900,
        "expected the full corpus, got {checked} cases"
    );
    assert!(
        substituted >= 120,
        "corpus should substitute widely, got {substituted}"
    );
    assert!(
        deviations >= 5,
        "deviation 11 should be exercised, got {deviations}"
    );
}
