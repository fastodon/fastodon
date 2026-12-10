use std::collections::HashMap;

use mastodon::app::views::admin::warning_presets::edit::{self, Edit};
use mastodon::app::views::admin::warning_presets::form::{self, FormFields};
use mastodon::app::views::admin::warning_presets::index::{self, Index};
use mastodon::app::views::admin::warning_presets::warning_preset::{self, WarningPreset};

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    page_title: String,
}

fn oracle() -> HashMap<String, Page> {
    serde_json::from_str(include_str!("fixtures/admin_warning_presets.json"))
        .expect("fixture parses")
}

const PRESETS: [(i64, &str, &str, &str); 3] = [
    (
        1,
        "Spam",
        "Please stop posting spam, this is your first warning.",
        "all_actions",
    ),
    (
        2,
        "",
        "A preset with no title at all, only a long body of text here.",
        "suspend",
    ),
    (
        3,
        "Blank category",
        "A preset saved without a category.",
        "",
    ),
];

fn delete_link(id: i64) -> String {
    format!(
        "<a data-confirm=\"Are you sure?\" class=\"table-action-link\" rel=\"nofollow\" \
         data-method=\"delete\" href=\"/admin/warning_presets/{id}\">\
         <svg class=\"icon material-delete\" role=\"img\"></svg> Delete</a>"
    )
}

fn items(can_destroy: bool) -> Vec<String> {
    PRESETS
        .iter()
        .map(|(id, title, text, action_category)| {
            let link = if can_destroy {
                delete_link(*id)
            } else {
                String::new()
            };
            warning_preset::render(&WarningPreset {
                locale: "en",
                title,
                text,
                action_category,
                edit_path: &format!("/admin/warning_presets/{id}/edit"),
                delete_link: &link,
            })
        })
        .collect()
}

/// `AccountWarningPreset.new`: the columns' defaults.
fn blank_fields() -> String {
    form::render(&FormFields {
        locale: "en",
        title: Some(""),
        text: Some(""),
        action_category: "all_actions",
        title_errors: &[],
        text_errors: &[],
        action_category_errors: &[],
    })
}

fn edit_body(index: usize) -> String {
    let (id, title, text, action_category) = PRESETS[index];
    edit::render(&Edit {
        locale: "en",
        url: &format!("/admin/warning_presets/{id}"),
        authenticity_token: None,
        persisted_id: id,
        error_messages: "",
        fields: &form::render(&FormFields {
            locale: "en",
            title: Some(title),
            text: Some(text),
            action_category,
            title_errors: &[],
            text_errors: &[],
            action_category_errors: &[],
        }),
    })
}

#[test]
fn the_admin_warning_presets_views_match_the_haml_oracle() {
    let cases = oracle();

    let empty = &cases["index_empty"];
    assert_eq!(index::page_title("en"), empty.page_title);
    assert_eq!(
        index::render(&Index {
            locale: "en",
            url: "/admin/warning_presets",
            authenticity_token: None,
            can_create: true,
            error_messages: "",
            fields: &blank_fields(),
            items: &[],
        }),
        empty.body
    );

    assert_eq!(
        index::render(&Index {
            locale: "en",
            url: "/admin/warning_presets",
            authenticity_token: None,
            can_create: true,
            error_messages: "",
            fields: &blank_fields(),
            items: &items(true),
        }),
        cases["index"].body
    );

    assert_eq!(
        index::render(&Index {
            locale: "en",
            url: "/admin/warning_presets",
            authenticity_token: None,
            can_create: false,
            error_messages: "",
            fields: &blank_fields(),
            items: &items(false),
        }),
        cases["index_no_create"].body
    );

    let edit_case = &cases["edit"];
    assert_eq!(edit::page_title("en"), edit_case.page_title);
    assert_eq!(edit_body(0), edit_case.body);
    assert_eq!(edit_body(1), cases["edit_categorized"].body);
}
