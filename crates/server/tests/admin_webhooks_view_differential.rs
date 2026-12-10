use std::collections::HashMap;

use mastodon::app::views::admin::webhooks::form::Fields;
use mastodon::app::views::admin::webhooks::{edit, form, index, new, show, webhook};

use crate::support::views::assets;

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    page_title: String,
    heading: String,
    heading_actions: String,
}

fn oracle() -> HashMap<String, Page> {
    serde_json::from_str(include_str!("fixtures/admin_webhooks.json")).expect("fixture parses")
}

fn none(_: &str) -> Vec<String> {
    Vec::new()
}

fn table_link(icon: &str, text: &str, path: &str, extra: &[(&str, &str)]) -> String {
    mastodon::app::helpers::admin_helpers::filter_helper::table_link_to(
        assets(),
        icon,
        text,
        path,
        extra,
    )
}

fn events(list: &[&str]) -> Vec<String> {
    list.iter().map(|event| (*event).to_owned()).collect()
}

fn item(id: i64, url: &str, list: &[&str], enabled: bool, can: bool) -> String {
    let events = events(list);
    webhook::render(&webhook::Webhook {
        locale: "en",
        url,
        path: &format!("/admin/webhooks/{id}"),
        assets: assets(),
        enabled,
        events: &events,
        edit_link: &if can {
            table_link(
                "edit",
                "Edit endpoint",
                &format!("/admin/webhooks/{id}/edit"),
                &[],
            )
        } else {
            String::new()
        },
        delete_link: &if can {
            table_link(
                "delete",
                "Delete",
                &format!("/admin/webhooks/{id}"),
                &[("method", "delete"), ("data-confirm", "Are you sure?")],
            )
        } else {
            String::new()
        },
    })
}

fn items(can: bool) -> Vec<String> {
    vec![
        item(
            1,
            "https://example.com/hook",
            &["account.created", "report.created"],
            true,
            can,
        ),
        item(
            2,
            "https://example.com/other",
            &["status.created"],
            false,
            can,
        ),
    ]
}

#[test]
fn the_admin_webhooks_views_match_the_haml_oracle() {
    let cases = oracle();

    let empty = &cases["index_empty"];
    assert_eq!(index::page_title("en"), empty.page_title);
    assert_eq!(
        index::heading_actions("en", true, "/admin/webhooks/new"),
        empty.heading_actions
    );
    assert_eq!(
        index::render(&index::Index {
            locale: "en",
            items: &[],
            pagination: "<!-- pagination -->",
        }),
        empty.body
    );

    assert_eq!(
        index::render(&index::Index {
            locale: "en",
            items: &items(true),
            pagination: "<!-- pagination -->",
        }),
        cases["index"].body
    );

    let read_only = &cases["index_read_only"];
    assert_eq!(
        index::heading_actions("en", false, "/admin/webhooks/new"),
        read_only.heading_actions
    );
    assert_eq!(
        index::render(&index::Index {
            locale: "en",
            items: &items(false),
            pagination: "<!-- pagination -->",
        }),
        read_only.body
    );

    let blank = Fields {
        locale: "en",
        url: None,
        template: None,
        events: &[],
        disabled_events: &[],
        error_messages: "",
        errors: &none,
    };
    let new_case = &cases["new"];
    assert_eq!(new::page_title("en"), new_case.page_title);
    assert_eq!(
        new::render(&new::New {
            url: "/admin/webhooks",
            authenticity_token: None,
            fields: &blank,
        }),
        new_case.body
    );

    let restricted = events(&[
        "report.created",
        "report.updated",
        "status.created",
        "status.updated",
    ]);
    let limited = Fields {
        disabled_events: &restricted,
        ..blank
    };
    assert_eq!(
        new::render(&new::New {
            url: "/admin/webhooks",
            authenticity_token: None,
            fields: &limited,
        }),
        cases["new_limited"].body
    );

    let selected = events(&["account.created", "report.created"]);
    let filled = Fields {
        locale: "en",
        url: Some("https://example.com/hook"),
        template: None,
        events: &selected,
        disabled_events: &[],
        error_messages: "",
        errors: &none,
    };
    let edit_case = &cases["edit"];
    assert_eq!(edit::page_title("en"), edit_case.page_title);
    assert_eq!(
        edit::render(&edit::Edit {
            id: 1,
            url: "/admin/webhooks/1",
            authenticity_token: None,
            fields: &filled,
        }),
        edit_case.body
    );

    let secret = "a".repeat(40);
    for (key, id, url, list, enabled, can) in [
        (
            "show_enabled",
            1,
            "https://example.com/hook",
            &["account.created", "report.created"][..],
            true,
            true,
        ),
        (
            "show_disabled",
            2,
            "https://example.com/other",
            &["status.created"][..],
            false,
            true,
        ),
        (
            "show_read_only",
            1,
            "https://example.com/hook",
            &["account.created", "report.created"][..],
            true,
            false,
        ),
    ] {
        let case = &cases[key];
        let list = events(list);
        assert_eq!(show::page_title("en"), case.page_title, "{key}");
        assert_eq!(
            show::heading(
                "en",
                assets(),
                url,
                &if can {
                    show::edit_action("en", &format!("/admin/webhooks/{id}/edit"))
                } else {
                    String::new()
                }
            ),
            case.heading,
            "{key}"
        );
        assert_eq!(
            show::render(&show::Show {
                locale: "en",
                url,
                enabled,
                events: &list,
                secret: &secret,
                toggle_link: &if can {
                    table_link(
                        "power_off",
                        if enabled { "Disable" } else { "Enable" },
                        &format!(
                            "/admin/webhooks/{id}/{}",
                            if enabled { "disable" } else { "enable" }
                        ),
                        &[("method", "post")],
                    )
                } else {
                    String::new()
                },
                rotate_link: &if can {
                    table_link(
                        "refresh",
                        "Rotate secret",
                        &format!("/admin/webhooks/{id}/secret/rotate"),
                        &[("method", "post")],
                    )
                } else {
                    String::new()
                },
            }),
            case.body,
            "{key}"
        );
    }

    assert_eq!(form::EVENTS.len(), 7);
}
