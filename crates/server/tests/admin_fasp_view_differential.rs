use std::collections::HashMap;

use mastodon::app::views::admin::fasp::debug::callbacks;
use mastodon::app::views::admin::fasp::providers::edit::Capability;
use mastodon::app::views::admin::fasp::{providers, registrations, shared};

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    page_title: String,
    heading: String,
}

fn oracle() -> HashMap<String, Page> {
    serde_json::from_str(include_str!("fixtures/admin_fasp.json")).expect("fixture parses")
}

const LINKS: &str =
    "<div class=\"content__heading__tabs\">\n<div id=\"fasp-links\">LINKS</div></div>\n";

fn table_link(icon: &str, text: &str, path: &str, extra: &[(&str, &str)]) -> String {
    mastodon::app::helpers::admin_helpers::filter_helper::table_link_to(
        crate::support::views::assets(),
        icon,
        text,
        path,
        extra,
    )
}

fn provider_items() -> Vec<String> {
    vec![
        providers::provider::render(&providers::provider::Provider {
            name: "Active Provider",
            base_url: "https://fasp.example",
            status: "Active",
            links: &[
                table_link("edit", "Edit Provider", "/admin/fasp/providers/1/edit", &[]),
                table_link(
                    "open_in_new",
                    "Sign In",
                    "https://fasp.example/login",
                    &[("target", "_blank")],
                ),
                table_link(
                    "repeat",
                    "Callback",
                    "/admin/fasp/providers/1/debug_calls",
                    &[("data-method", "post")],
                ),
                table_link(
                    "close",
                    "Delete",
                    "/admin/fasp/providers/1",
                    &[("method", "delete"), ("data-confirm", "Are you sure?")],
                ),
            ],
        }),
        providers::provider::render(&providers::provider::Provider {
            name: "Pending Provider",
            base_url: "https://other.example",
            status: "Registration requested",
            links: &[
                table_link(
                    "check",
                    "Finish registration",
                    "/admin/fasp/providers/2/registration/new",
                    &[],
                ),
                table_link(
                    "close",
                    "Delete",
                    "/admin/fasp/providers/2",
                    &[("method", "delete"), ("data-confirm", "Are you sure?")],
                ),
            ],
        }),
    ]
}

#[test]
fn the_admin_fasp_views_match_the_haml_oracle() {
    let cases = oracle();

    let empty = &cases["providers_empty"];
    assert_eq!(providers::index::page_title("en"), empty.page_title);
    assert_eq!(
        shared::heading("Fediverse Auxiliary Service Providers", LINKS),
        empty.heading
    );
    assert_eq!(
        providers::index::render(&providers::index::Index {
            locale: "en",
            items: &[],
        }),
        empty.body
    );
    assert_eq!(
        providers::index::render(&providers::index::Index {
            locale: "en",
            items: &provider_items(),
        }),
        cases["providers"].body
    );

    let capabilities = [
        Capability {
            id: 11,
            name: "callback",
            enabled: true,
        },
        Capability {
            id: 12,
            name: "data_sharing",
            enabled: false,
        },
    ];
    let edit_case = &cases["provider_edit"];
    assert_eq!(providers::edit::page_title("en"), edit_case.page_title);
    assert_eq!(
        providers::edit::render(&providers::edit::Edit {
            locale: "en",
            assets: crate::support::views::assets(),
            capabilities: &capabilities,
        }),
        edit_case.body
    );
    assert_eq!(
        providers::edit::render(&providers::edit::Edit {
            locale: "en",
            assets: crate::support::views::assets(),
            capabilities: &[],
        }),
        cases["provider_edit_empty"].body
    );

    let registration = &cases["registration_new"];
    assert_eq!(
        registrations::new::page_title("en"),
        registration.page_title
    );
    assert_eq!(
        registrations::new::render(&registrations::new::New {
            locale: "en",
            url: "/admin/fasp/providers/2/registration",
            reject_path: "/admin/fasp/providers/2",
            authenticity_token: None,
            name: "Pending Provider",
            // The generator's provider key, as `#provider_public_key_fingerprint` gives it.
            fingerprint: "Hn0YlC/IwXQmjxjTzkLm4kzhD1DHsX2SIEDQV8dkk0A=",
        }),
        registration.body
    );

    let callbacks_empty = &cases["callbacks_empty"];
    assert_eq!(
        callbacks::index::page_title("en"),
        callbacks_empty.page_title
    );
    assert_eq!(
        shared::heading("Debug Callbacks", LINKS),
        callbacks_empty.heading
    );
    assert_eq!(
        callbacks::index::render(&callbacks::index::Index {
            locale: "en",
            items: &[],
        }),
        callbacks_empty.body
    );

    let item = callbacks::callback::render(&callbacks::callback::Callback {
        provider_name: "Active Provider",
        provider_base_url: "https://fasp.example",
        ip: "203.0.113.5",
        created_at_iso8601: "2023-11-14T22:13:20Z",
        request_body: "{\"ok\":true}",
        delete_link: &table_link(
            "close",
            "Delete",
            "/admin/fasp/debug/callbacks/7",
            &[("method", "delete"), ("data-confirm", "Are you sure?")],
        ),
    });
    assert_eq!(
        callbacks::index::render(&callbacks::index::Index {
            locale: "en",
            items: &[item],
        }),
        cases["callbacks"].body
    );
}
