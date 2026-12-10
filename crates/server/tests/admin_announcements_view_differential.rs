use crate::support::views::{assets_class_first, symbol_class_first};
use std::collections::HashMap;

use mastodon::app::views::admin::announcements::announcement::{self, Announcement};
use mastodon::app::views::admin::announcements::edit::{self, Edit};
use mastodon::app::views::admin::announcements::form::{self, FormFields};
use mastodon::app::views::admin::announcements::index::{self, Index};
use mastodon::app::views::admin::announcements::new::{self, New};
use mastodon::app::views::admin::announcements::preview::{self, Preview};

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    page_title: String,
    heading_actions: String,
}

fn oracle() -> HashMap<String, Page> {
    serde_json::from_str(include_str!("fixtures/admin_announcements.json")).expect("fixture parses")
}

const PATTERN: &str = r"\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2}";
const PLACEHOLDER: &str = "2026-08-06T12:00";

fn none(_: &str) -> Vec<String> {
    Vec::new()
}

fn table_link(icon: &str, label: &str, path: &str, method: Option<&str>) -> String {
    match method {
        Some(method) => format!(
            "<a data-confirm=\"Are you sure?\" class=\"table-action-link\" rel=\"nofollow\" \
             data-method=\"{method}\" href=\"{path}\">{}{label}</a>",
            symbol_class_first(icon)
        ),
        None => format!(
            "<a class=\"table-action-link\" href=\"{path}\">{}{label}</a>",
            symbol_class_first(icon)
        ),
    }
}

fn item(id: i64, text: &str, meta: &str, published: bool, can: bool) -> String {
    let notify = if can {
        table_link(
            "mail",
            "Notify users",
            &format!("/admin/announcements/{id}/preview"),
            None,
        )
    } else {
        String::new()
    };
    let toggle = if can {
        if published {
            table_link(
                "toggle_off",
                "Unpublish",
                &format!("/admin/announcements/{id}/unpublish"),
                Some("post"),
            )
        } else {
            table_link(
                "toggle_on",
                "Publish",
                &format!("/admin/announcements/{id}/publish"),
                Some("post"),
            )
        }
    } else {
        String::new()
    };
    let delete = if can {
        table_link(
            "delete",
            "Delete",
            &format!("/admin/announcements/{id}"),
            Some("delete"),
        )
    } else {
        String::new()
    };

    announcement::render(&Announcement {
        id,
        text,
        meta,
        edit_path: &format!("/admin/announcements/{id}/edit"),
        notify_link: &notify,
        toggle_link: &toggle,
        delete_link: &delete,
    })
}

fn page(items: &[String], count: &str) -> String {
    index::render(&Index {
        locale: "en",
        all_link: "<a href=\"/admin/announcements?\">All</a>",
        live_link: &format!(
            "<a class=\"selected\" href=\"/admin/announcements?published=1\">{}</a>",
            index::live_label("en", count)
        ),
        items,
        pagination: "<!-- pagination -->",
    })
}

#[test]
fn the_admin_announcements_views_match_the_haml_oracle() {
    let cases = oracle();

    let empty = &cases["index_empty"];
    assert_eq!(index::page_title("en"), empty.page_title);
    assert_eq!(
        index::heading_actions("en", "/admin/announcements/new"),
        empty.heading_actions
    );
    assert_eq!(page(&[], "0"), empty.body);

    let listed = vec![
        item(
            1,
            "Server maintenance tonight",
            "Nov 14, 2023, 22:13",
            true,
            true,
        ),
        item(
            2,
            "Upcoming downtime",
            "Scheduled for Nov 16, 2023, 02:00",
            false,
            true,
        ),
    ];
    assert_eq!(page(&listed, "1"), cases["index"].body);

    let read_only = vec![item(
        1,
        "Server maintenance tonight",
        "Nov 14, 2023, 22:13",
        true,
        false,
    )];
    assert_eq!(page(&read_only, "1"), cases["index_read_only"].body);

    let fields = |text: Option<&str>, published: bool| {
        form::render(&FormFields {
            locale: "en",
            starts_at: None,
            ends_at: None,
            all_day: false,
            text,
            scheduled_at: None,
            published,
            datetime_pattern: PATTERN,
            datetime_placeholder: PLACEHOLDER,
            errors: &none,
        })
    };

    let new_case = &cases["new"];
    assert_eq!(new::page_title("en"), new_case.page_title);
    assert_eq!(
        new::render(&New {
            locale: "en",
            url: "/admin/announcements",
            authenticity_token: None,
            error_messages: "",
            fields: &fields(None, false),
        }),
        new_case.body
    );

    let edit_case = &cases["edit"];
    assert_eq!(edit::page_title("en"), edit_case.page_title);
    assert_eq!(
        edit::render(&Edit {
            locale: "en",
            url: "/admin/announcements/1",
            authenticity_token: None,
            persisted_id: 1,
            error_messages: "",
            fields: &fields(Some("Server maintenance tonight"), true),
        }),
        edit_case.body
    );

    let preview_case = &cases["preview"];
    assert_eq!(preview::page_title("en"), preview_case.page_title);
    assert_eq!(
        preview::heading_actions("en", assets_class_first(), "/admin/announcements"),
        preview_case.heading_actions
    );
    assert_eq!(
        preview::render(&Preview {
            locale: "en",
            user_count: 1234,
            display_count: "1234",
            text_html: "<p>Server maintenance tonight</p>",
            test_path: "/admin/announcements/1/test",
            distribution_path: "/admin/announcements/1/distribution",
            email: "admin@example.test",
        }),
        preview_case.body
    );
}
