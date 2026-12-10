use std::collections::HashMap;

use mastodon::app::views::disputes::strikes::card::{self, Card, Media, StatusEntry};

fn oracle() -> HashMap<String, String> {
    let raw: HashMap<String, serde_json::Value> =
        serde_json::from_str(include_str!("fixtures/disputes_strikes.json"))
            .expect("fixture parses");
    raw.into_iter()
        .filter_map(|(key, value)| value.as_str().map(|value| (key, value.to_owned())))
        .collect()
}

fn base<'a>() -> Card<'a> {
    Card {
        locale: "en",
        domain: "local.example",
        action: "none",
        text: "",
        linkified_text: "",
        report_category: None,
        rules: &[],
        statuses: &[],
        assets: crate::support::views::assets_class_first(),
    }
}

#[test]
fn the_strike_card_partial_matches_the_haml_oracle() {
    let cases = oracle();

    assert_eq!(card::render(&base()), cases["card_minimal"]);
    assert_eq!(
        card::render(&Card {
            action: "suspend",
            ..base()
        }),
        cases["card_action"]
    );
    assert_eq!(
        card::render(&Card {
            action: "silence",
            text: "because <b>reasons</b>",
            linkified_text: "<p>because &lt;b&gt;reasons&lt;/b&gt;</p>",
            ..base()
        }),
        cases["card_text"]
    );

    let rules = ["No spam".to_owned()];
    assert_eq!(
        card::render(&Card {
            action: "silence",
            report_category: Some("violation"),
            rules: &rules,
            ..base()
        }),
        cases["card_report"]
    );
    assert_eq!(
        card::render(&Card {
            action: "silence",
            report_category: Some("spam"),
            ..base()
        }),
        cases["card_report_spam"]
    );

    let created_at = chrono::NaiveDate::from_ymd_opt(2026, 2, 3)
        .and_then(|date| date.and_hms_opt(4, 5, 6))
        .expect("timestamp");
    let media = [Media {
        description: "a picture",
        file_name: "pic.png",
    }];
    let statuses = [
        StatusEntry {
            id: "11".to_owned(),
            present: true,
            preview: "preview-11",
            media: &media,
            url: "https://local.example/@alice/11",
            created_at,
            application: Some("Testapp"),
        },
        StatusEntry {
            id: "12".to_owned(),
            present: false,
            preview: "",
            media: &[],
            url: "",
            created_at,
            application: None,
        },
    ];
    assert_eq!(
        card::render(&Card {
            action: "delete_statuses",
            statuses: &statuses,
            ..base()
        }),
        cases["card_statuses"]
    );
}
