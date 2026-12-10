use std::collections::HashMap;

use mastodon::vendor::distance_in_words::distance_of_time_in_words;

#[derive(serde::Deserialize)]
struct Case {
    offset: i64,
    include_seconds: bool,
    text: String,
}

fn oracle() -> HashMap<String, Vec<Case>> {
    serde_json::from_str(include_str!("fixtures/distance_in_words.json")).expect("fixture parses")
}

fn base() -> chrono::NaiveDateTime {
    chrono::NaiveDate::from_ymd_opt(2026, 3, 15)
        .and_then(|date| date.and_hms_opt(12, 0, 0))
        .expect("timestamp")
}

#[test]
fn distance_of_time_in_words_matches_the_action_view_oracle() {
    for (locale, cases) in oracle() {
        for case in cases {
            let to = base() + chrono::Duration::seconds(case.offset);
            assert_eq!(
                distance_of_time_in_words(base(), to, case.include_seconds, &locale),
                case.text,
                "locale {locale} offset {} include_seconds {}",
                case.offset,
                case.include_seconds
            );
        }
    }
}
