use std::collections::HashMap;

use mastodon::vendor::kaminari::{self, Options};

fn oracle() -> HashMap<String, String> {
    serde_json::from_str(include_str!("fixtures/kaminari.json")).expect("fixture parses")
}

fn options<'a>(current_page: i64, total_pages: i64) -> Options<'a> {
    Options {
        prev_label: "Prev",
        next_label: "Next",
        truncate: "&hellip;",
        ..Options::new(
            crate::support::views::assets_class_first(),
            current_page,
            total_pages,
        )
    }
}

fn url_for(page: i64) -> String {
    if page <= 1 {
        "/list".to_owned()
    } else {
        format!("/list?page={page}")
    }
}

#[test]
fn the_paginator_matches_the_kaminari_oracle() {
    let cases = oracle();
    let check = |key: &str, current: i64, total: i64| {
        assert_eq!(
            kaminari::render(&options(current, total), &url_for),
            cases[key],
            "case {key}"
        );
    };

    check("single", 1, 1);
    check("two_first", 1, 2);
    check("two_last", 2, 2);
    check("five_middle", 3, 5);
    check("twenty_first", 1, 20);
    check("twenty_middle", 10, 20);
    check("twenty_last", 20, 20);
    check("nine_middle", 5, 9);
    check("seven_second", 2, 7);
}
