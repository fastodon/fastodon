use crate::support::views::{assets_class_first, symbol_class_first};
use std::collections::HashMap;

use mastodon::app::views::admin::rules::edit::{self, Edit};
use mastodon::app::views::admin::rules::form::{self, FormFields};
use mastodon::app::views::admin::rules::index::{self, Index};
use mastodon::app::views::admin::rules::new::{self, New};
use mastodon::app::views::admin::rules::rule::{self, Rule};
use mastodon::app::views::admin::rules::translation_fields::{self, TranslationFields};

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    page_title: String,
    heading_actions: String,
}

fn oracle() -> HashMap<String, Page> {
    serde_json::from_str(include_str!("fixtures/admin_rules.json")).expect("fixture parses")
}

const RULES: [(i64, &str, &str); 3] = [
    (
        1,
        "Be excellent to each other",
        "Treat everybody with respect.",
    ),
    (2, "No spam, and no advertising of any kind whatsoever", ""),
    (3, "Third rule", "Third hint"),
];

fn action_link(icon: &str, label: &str, path: &str, method: &str, confirm: bool) -> String {
    let confirm = if confirm {
        "data-confirm=\"Are you sure?\" ".to_owned()
    } else {
        String::new()
    };
    format!(
        "<a {confirm}class=\"table-action-link\" rel=\"nofollow\" data-method=\"{method}\" \
         href=\"{path}\">{}{label}</a>",
        symbol_class_first(icon)
    )
}

fn items(can: bool) -> Vec<String> {
    RULES
        .iter()
        .enumerate()
        .map(|(position, (id, text, hint))| {
            let first = position == 0;
            let last = position == RULES.len() - 1;
            let up = if can && !first {
                action_link(
                    "arrow_upward",
                    "Move up",
                    &format!("/admin/rules/{id}/move_up"),
                    "post",
                    false,
                )
            } else {
                String::new()
            };
            let down = if can && !last {
                action_link(
                    "arrow_downward",
                    "Move down",
                    &format!("/admin/rules/{id}/move_down"),
                    "post",
                    false,
                )
            } else {
                String::new()
            };
            let delete = if can {
                action_link(
                    "delete",
                    "Delete",
                    &format!("/admin/rules/{id}"),
                    "delete",
                    true,
                )
            } else {
                String::new()
            };
            rule::render(&Rule {
                position: position + 1,
                text,
                hint,
                edit_path: &format!("/admin/rules/{id}/edit"),
                move_up_link: &up,
                delete_link: &delete,
                move_down_link: &down,
            })
        })
        .collect()
}

fn languages() -> Vec<(String, String)> {
    vec![
        ("English (English)".to_owned(), "en".to_owned()),
        ("Français (French)".to_owned(), "fr".to_owned()),
    ]
}

fn translation(
    index: &str,
    id: Option<i64>,
    language: &str,
    text: Option<&str>,
    hint: Option<&str>,
) -> String {
    translation_fields::render(&TranslationFields {
        locale: "en",
        index,
        id,
        language: Some(language),
        text,
        hint,
        languages: &languages(),
        language_errors: &[],
        text_errors: &[],
        hint_errors: &[],
        assets: assets_class_first(),
    })
}

#[test]
fn the_admin_rules_views_match_the_haml_oracle() {
    let cases = oracle();

    let empty = &cases["index_empty"];
    assert_eq!(index::page_title("en"), empty.page_title);
    assert_eq!(
        index::heading_actions("en", true, "/admin/rules/new"),
        empty.heading_actions
    );
    assert_eq!(
        index::render(&Index {
            locale: "en",
            items: &[]
        }),
        empty.body
    );

    assert_eq!(
        index::render(&Index {
            locale: "en",
            items: &items(true),
        }),
        cases["index"].body
    );
    assert_eq!(
        index::heading_actions("en", false, "/admin/rules/new"),
        cases["index_no_create"].heading_actions
    );
    assert_eq!(
        index::render(&Index {
            locale: "en",
            items: &items(false),
        }),
        cases["index_no_create"].body
    );

    let new_case = &cases["new"];
    assert_eq!(new::page_title("en"), new_case.page_title);
    assert_eq!(
        new::render(&New {
            locale: "en",
            url: "/admin/rules",
            authenticity_token: None,
            error_messages: "",
            fields: &form::render(&FormFields {
                locale: "en",
                text: None,
                hint: None,
                text_errors: &[],
                hint_errors: &[],
            }),
        }),
        new_case.body
    );

    let edit_case = &cases["edit"];
    assert_eq!(edit::page_title("en"), edit_case.page_title);
    let template = translation_fields::render(&TranslationFields {
        locale: "en",
        index: "new_translations",
        id: None,
        language: None,
        text: None,
        hint: None,
        languages: &languages(),
        language_errors: &[],
        text_errors: &[],
        hint_errors: &[],
        assets: assets_class_first(),
    });
    assert_eq!(
        edit::render(&Edit {
            locale: "en",
            url: "/admin/rules/1",
            authenticity_token: None,
            persisted_id: 1,
            error_messages: "",
            fields: &form::render(&FormFields {
                locale: "en",
                text: Some(RULES[0].1),
                hint: Some(RULES[0].2),
                text_errors: &[],
                hint_errors: &[],
            }),
            translation_rows: &[
                translation("0", Some(7), "en", Some("Be excellent"), Some("Respect")),
                translation("1", None, "fr", None, None),
            ],
            add_translation_link: &edit::add_translation_link(
                "en",
                assets_class_first(),
                &template
            ),
        }),
        edit_case.body
    );
}
