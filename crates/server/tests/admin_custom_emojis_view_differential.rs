use crate::support::views::assets_class_first;
use std::collections::HashMap;

use mastodon::app::views::admin::custom_emojis::custom_emoji::{self, CustomEmoji};
use mastodon::app::views::admin::custom_emojis::index::{self, Batch, Index};
use mastodon::app::views::admin::custom_emojis::new::{self, New};

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    page_title: String,
    heading_actions: String,
}

fn oracle() -> HashMap<String, Page> {
    serde_json::from_str(include_str!("fixtures/admin_custom_emojis.json")).expect("fixture parses")
}

const NOTHING_HERE: &str = "<div class=\"nothing-here nothing-here--under-tabs\">NOTHING</div>";

fn none(_: &str) -> Vec<String> {
    Vec::new()
}

fn items() -> Vec<String> {
    let emojis = [
        CustomEmoji {
            locale: "en",
            id: 1,
            shortcode: "blobcat",
            image_tag: "",
            domain: None,
            category: Some("Animals"),
            has_local_counterpart: false,
            disabled: false,
            visible_in_picker: true,
        },
        CustomEmoji {
            locale: "en",
            id: 2,
            shortcode: "uncategorized",
            image_tag: "",
            domain: None,
            category: None,
            has_local_counterpart: false,
            disabled: true,
            visible_in_picker: false,
        },
        CustomEmoji {
            locale: "en",
            id: 3,
            shortcode: "remote",
            image_tag: "",
            domain: Some("remote.example"),
            category: None,
            has_local_counterpart: false,
            disabled: false,
            visible_in_picker: true,
        },
        CustomEmoji {
            locale: "en",
            id: 4,
            shortcode: "mirrored",
            image_tag: "",
            domain: Some("other.example"),
            category: None,
            has_local_counterpart: true,
            disabled: false,
            visible_in_picker: true,
        },
    ];
    emojis
        .iter()
        .map(|emoji| {
            let image_tag = format!(
                "<img class=\"emojione\" alt=\":{}:\" src=\"/emoji.png\" />",
                emoji.shortcode
            );
            custom_emoji::render(&CustomEmoji {
                image_tag: &image_tag,
                ..*emoji
            })
        })
        .collect()
}

/// The generator's `filter_link_to` stub links without the selection class.
fn location_links() -> Vec<String> {
    vec![
        "<a href=\"/admin/custom_emojis?\">All</a>".to_owned(),
        "<a href=\"/admin/custom_emojis?local=1\">Local</a>".to_owned(),
        "<a href=\"/admin/custom_emojis?remote=1\">Remote</a>".to_owned(),
    ]
}

fn buttons(local: bool, can_destroy: bool, can_copy: bool) -> Vec<Batch<'static>> {
    let mut list: Vec<Batch<'static>> = Vec::new();
    if local {
        list.push(Batch {
            name: "update",
            icon: "save",
            label: "Save changes",
        });
        list.push(Batch {
            name: "list",
            icon: "visibility",
            label: "List",
        });
        list.push(Batch {
            name: "unlist",
            icon: "visibility_off",
            label: "Unlist",
        });
    }
    list.push(Batch {
        name: "enable",
        icon: "radio_button_checked",
        label: "Enable",
    });
    list.push(Batch {
        name: "disable",
        icon: "radio_button_unchecked",
        label: "Disable",
    });
    if can_destroy {
        list.push(Batch {
            name: "delete",
            icon: "close",
            label: "Delete",
        });
    }
    if can_copy && !local {
        list.push(Batch {
            name: "copy",
            icon: "content_copy",
            label: "Copy",
        });
    }
    list
}

fn categories() -> Vec<(String, String)> {
    vec![
        ("Animals".to_owned(), "1".to_owned()),
        ("Faces".to_owned(), "2".to_owned()),
    ]
}

fn page(
    items: &[String],
    carried: &[(String, String)],
    local: bool,
    can: bool,
    search_fields: &[(&str, Option<String>)],
) -> String {
    index::render(&Index {
        locale: "en",
        assets: assets_class_first(),
        search_url: "https://cb6e6126.ngrok.io/admin/custom_emojis",
        reset_path: "/admin/custom_emojis",
        batch_path: "/admin/custom_emojis/batch",
        authenticity_token: None,
        carried,
        page: "1",
        location_links: &location_links(),
        search_fields,
        buttons: &buttons(local, can, can),
        local,
        categories: &categories(),
        items,
        nothing_here: NOTHING_HERE,
        pagination: "<!-- pagination -->",
    })
}

#[test]
fn the_admin_custom_emojis_views_match_the_haml_oracle() {
    let cases = oracle();
    let both: Vec<(&str, Option<String>)> = vec![("shortcode", None), ("by_domain", None)];

    let empty = &cases["index_empty"];
    assert_eq!(index::page_title("en"), empty.page_title);
    assert_eq!(
        index::heading_actions("en", true, "/admin/custom_emojis/new"),
        empty.heading_actions
    );
    assert_eq!(page(&[], &[], false, true, &both), empty.body);
    assert_eq!(
        page(&items(), &[], false, true, &both),
        cases["index_all"].body
    );

    let local_carried = vec![("local".to_owned(), "1".to_owned())];
    let local_fields: Vec<(&str, Option<String>)> = vec![("shortcode", None)];
    assert_eq!(
        page(&items(), &local_carried, true, true, &local_fields),
        cases["index_local"].body
    );

    let remote_carried = vec![
        ("remote".to_owned(), "1".to_owned()),
        ("by_domain".to_owned(), "remote.example".to_owned()),
    ];
    let remote_fields: Vec<(&str, Option<String>)> = vec![
        ("shortcode", None),
        ("by_domain", Some("remote.example".to_owned())),
    ];
    assert_eq!(
        page(&items(), &remote_carried, false, true, &remote_fields),
        cases["index_remote"].body
    );

    assert_eq!(
        index::heading_actions("en", false, "/admin/custom_emojis/new"),
        cases["index_read_only"].heading_actions
    );
    assert_eq!(
        page(&items(), &[], false, false, &both),
        cases["index_read_only"].body
    );

    let new_case = &cases["new"];
    assert_eq!(new::page_title("en"), new_case.page_title);
    assert_eq!(
        new::render(&New {
            locale: "en",
            url: "/admin/custom_emojis",
            authenticity_token: None,
            // `CustomEmoji.new`: the column defaults to "".
            shortcode: Some(""),
            size_limit: "256 KB",
            error_messages: "",
            errors: &none,
        }),
        new_case.body
    );
}
