use crate::support::views::assets;
use std::collections::HashMap;

use mastodon::app::views::admin::instances::show::{Availability, Delivery};
use mastodon::app::views::admin::instances::{dashboard, index, instance, show};
use mastodon::app::views::admin::moderation_suggestions::moderation_suggestions;
use mastodon::config::Routes;
use mastodon::vendor::action_view::{self, AttrValue, Content};

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    page_title: String,
    heading_actions: String,
}

fn oracle() -> HashMap<String, Page> {
    serde_json::from_str(include_str!("fixtures/admin_instances.json")).expect("fixture parses")
}

const DATE_RANGE: &str = "<span class=\"date-range\">2023-11-09..2023-11-14</span>";
const POLICY: &str = "<span class=\"policy\">POLICY(9)</span>";

fn none(_: &str) -> Vec<String> {
    Vec::new()
}

fn button(label: &str, path: &str, extra: &[(&str, &str)]) -> String {
    let mut attributes = vec![("class".to_owned(), AttrValue::str("button"))];
    for (key, value) in extra {
        attributes.push(((*key).to_owned(), AttrValue::str(*value)));
    }
    action_view::link_to(Some(&Content::text(label)), path, &attributes)
}

fn plain_link(label: &str, path: &str, extra: &[(&str, &str)]) -> String {
    let attributes: Vec<(String, AttrValue)> = extra
        .iter()
        .map(|(key, value)| ((*key).to_owned(), AttrValue::str(*value)))
        .collect();
    action_view::link_to(Some(&Content::text(label)), path, &attributes)
}

fn items() -> Vec<String> {
    vec![
        instance::render(&instance::Instance {
            locale: "en",
            domain: "blocked.example",
            path: "/admin/instances/blocked.example",
            assets: assets(),
            failing: true,
            policy_list: Some(POLICY),
            public_comment: Some("spam"),
            private_comment: Some("internal note"),
            allowed: false,
            accounts_count: 12,
            friendly_accounts_count: "12",
        }),
        instance::render(&instance::Instance {
            locale: "en",
            domain: "allowed.example",
            path: "/admin/instances/allowed.example",
            assets: assets(),
            failing: false,
            policy_list: None,
            public_comment: None,
            private_comment: None,
            allowed: true,
            accounts_count: 3,
            friendly_accounts_count: "3",
        }),
        instance::render(&instance::Instance {
            locale: "en",
            domain: "plain.example",
            path: "/admin/instances/plain.example",
            assets: assets(),
            failing: false,
            policy_list: None,
            public_comment: None,
            private_comment: None,
            allowed: false,
            accounts_count: 0,
            friendly_accounts_count: "0",
        }),
    ]
}

fn moderation_links(limited_federation: bool) -> Vec<String> {
    let mut links = vec!["<a href=\"?\">All</a>".to_owned()];
    if !limited_federation {
        links.push("<a href=\"?limited=1\">Limited</a>".to_owned());
    }
    links
}

fn availability_links() -> Vec<String> {
    vec![
        "<a href=\"?\">All</a>".to_owned(),
        "<a href=\"?availability=failing\">Failing</a>".to_owned(),
        "<a href=\"?availability=unavailable\">Unavailable</a>".to_owned(),
    ]
}

fn index_page(
    items: &[String],
    limited_federation: bool,
    carried: &[(String, String)],
    by_domain: Option<&str>,
) -> String {
    index::render(&index::Index {
        locale: "en",
        limited_federation,
        search_url: "https://cb6e6126.ngrok.io/admin/instances",
        reset_path: "/admin/instances",
        carried,
        by_domain,
        moderation_links: &moderation_links(limited_federation),
        availability_links: &availability_links(),
        items,
        pagination: "<!-- pagination -->",
    })
}

fn dashboard_for(domain: &str) -> String {
    dashboard::render(&dashboard::Dashboard {
        locale: "en",
        domain,
        period_start_at: "2023-11-09",
        period_end_at: "2023-11-14",
        accounts_href: Some("/admin/accounts"),
        reports_href: Some("/admin/reports"),
        assets: assets(),
    })
}

fn note_item() -> String {
    use mastodon::app::views::admin::report_notes::report_note;

    report_note::render(&report_note::ReportNote {
        dom_id: &report_note::dom_id(report_note::Kind::InstanceModerationNote, 3),
        avatar_url: "/avatars/original/missing.png",
        account_username: "moderator",
        account_path: "/admin/accounts/5",
        created_at_iso8601: "2023-11-14T22:13:20Z",
        created_at_title: "2023-11-14 22:13:20 UTC",
        created_at_date: "Nov 14, 2023",
        content_html: "<p>A note about the instance</p>",
        delete_link: &mastodon::app::helpers::admin_helpers::filter_helper::table_link_to(
            assets(),
            "delete",
            "Delete",
            "/admin/instances/blocked.example/moderation_notes/3",
            &[("method", "delete")],
        ),
    })
}

fn availability() -> Vec<Availability<'static>> {
    vec![
        Availability {
            date_title: "Nov 13, 2023",
            failing: false,
        },
        Availability {
            date_title: "Nov 14, 2023",
            failing: true,
        },
    ]
}

#[test]
fn the_admin_instances_views_match_the_haml_oracle() {
    let cases = oracle();

    let empty = &cases["index_empty"];
    assert_eq!(index::page_title("en"), empty.page_title);
    assert_eq!(index_page(&[], false, &[], None), empty.body);

    let block_actions = index::heading_actions(&[
        index::HeadingAction {
            label: "Add new domain block",
            path: "/admin/domain_blocks/new",
            id: Some("add-instance-button"),
        },
        index::HeadingAction {
            label: "Export",
            path: "/admin/export_domain_blocks/export.csv",
            id: None,
        },
        index::HeadingAction {
            label: "Import",
            path: "/admin/export_domain_blocks/new",
            id: None,
        },
    ]);
    assert_eq!(block_actions, cases["index"].heading_actions);
    assert_eq!(index_page(&items(), false, &[], None), cases["index"].body);

    let allow_actions = index::heading_actions(&[
        index::HeadingAction {
            label: "Allow federation with domain",
            path: "/admin/domain_allows/new",
            id: Some("add-instance-button"),
        },
        index::HeadingAction {
            label: "Export",
            path: "/admin/export_domain_allows/export.csv",
            id: None,
        },
        index::HeadingAction {
            label: "Import",
            path: "/admin/export_domain_allows/new",
            id: None,
        },
    ]);
    assert_eq!(
        allow_actions,
        cases["index_limited_federation"].heading_actions
    );
    assert_eq!(
        index_page(&items(), true, &[], None),
        cases["index_limited_federation"].body
    );

    let carried = vec![
        ("limited".to_owned(), "1".to_owned()),
        ("by_domain".to_owned(), "blocked.example".to_owned()),
    ];
    assert_eq!(
        index_page(&items(), false, &carried, Some("blocked.example")),
        cases["index_filtered"].body
    );

    let confirm = &[("data-confirm", "Are you sure?"), ("data-method", "delete")];
    let block_links = format!(
        "{}\n{}\n",
        button("Edit domain block", "/admin/domain_blocks/9/edit", &[]),
        button("Undo domain block", "/admin/domain_blocks/9", confirm),
    );
    let notes = vec![note_item()];
    let dashboard = dashboard_for("blocked.example");
    let show_case = &cases["show"];
    assert_eq!(show::page_title("blocked.example"), show_case.page_title);
    assert_eq!(DATE_RANGE.to_owned() + "\n", show_case.heading_actions);
    assert_eq!(
        show::render(&show::Show {
            locale: "en",
            domain: "blocked.example",
            persisted: true,
            can_view_dashboard: true,
            dashboard: &dashboard,
            limited_federation: false,
            policy_list: Some(POLICY),
            moderation_subscription_link: None,
            advisories: None,
            private_comment: Some("internal note"),
            public_comment: Some("spam"),
            domain_block_links: &block_links,
            domain_allow_links: "",
            action_logs: &[],
            view_all_logs_link: "",
            notes: &notes,
            note_form_url: "/admin/instances/blocked.example/moderation_notes",
            authenticity_token: None,
            note_content: None,
            note_autofocus: false,
            note_error_messages: "",
            note_errors: &none,
            availability: &availability(),
            delivery: Some(&Delivery::Failing {
                days: 2,
                clear_link: &plain_link(
                    "Clear delivery errors",
                    "/admin/instances/blocked.example/clear_delivery_errors",
                    &[("data-confirm", "Are you sure?"), ("data-method", "post")],
                ),
                stop_link: &plain_link(
                    "Stop delivery",
                    "/admin/instances/blocked.example/stop_delivery",
                    &[("data-confirm", "Are you sure?"), ("data-method", "post")],
                ),
            }),
            purge_link: Some(&plain_link(
                "Purge",
                "/admin/instances/blocked.example",
                &[
                    (
                        "data-confirm",
                        "Are you sure you want to permanently delete data from this domain?",
                    ),
                    ("data-method", "delete"),
                    ("class", "button button--destructive"),
                ],
            )),
        }),
        show_case.body
    );

    let add_block = |domain: &str| {
        format!(
            "{}\n",
            button(
                "Add new domain block",
                &format!("/admin/domain_blocks/new?_domain={domain}"),
                &[]
            )
        )
    };
    let dashboard = dashboard_for("gone.example");
    assert_eq!(
        show::render(&show::Show {
            locale: "en",
            domain: "gone.example",
            persisted: true,
            can_view_dashboard: true,
            dashboard: &dashboard,
            limited_federation: false,
            policy_list: None,
            moderation_subscription_link: None,
            advisories: None,
            private_comment: None,
            public_comment: None,
            domain_block_links: &add_block("gone.example"),
            domain_allow_links: "",
            action_logs: &[],
            view_all_logs_link: "",
            notes: &[],
            note_form_url: "/admin/instances/gone.example/moderation_notes",
            authenticity_token: None,
            note_content: None,
            note_autofocus: false,
            note_error_messages: "",
            note_errors: &none,
            availability: &availability(),
            delivery: Some(&Delivery::Unavailable {
                since: "Nov 14, 2023",
                restart_link: &plain_link(
                    "Restart delivery",
                    "/admin/instances/gone.example/restart_delivery",
                    &[("data-confirm", "Are you sure?"), ("data-method", "post")],
                ),
            }),
            purge_link: None,
        }),
        cases["show_unavailable"].body
    );

    let dashboard = dashboard_for("fine.example");
    let healthy = |can_view_dashboard: bool, limited_federation: bool, allow_links: &str| {
        show::render(&show::Show {
            locale: "en",
            domain: "fine.example",
            persisted: true,
            can_view_dashboard,
            dashboard: &dashboard,
            limited_federation,
            policy_list: None,
            moderation_subscription_link: None,
            advisories: None,
            private_comment: None,
            public_comment: None,
            domain_block_links: &add_block("fine.example"),
            domain_allow_links: allow_links,
            action_logs: &[],
            view_all_logs_link: "",
            notes: &[],
            note_form_url: "/admin/instances/fine.example/moderation_notes",
            authenticity_token: None,
            note_content: None,
            note_autofocus: false,
            note_error_messages: "",
            note_errors: &none,
            availability: &availability(),
            delivery: Some(&Delivery::Healthy {
                stop_link: &plain_link(
                    "Stop delivery",
                    "/admin/instances/fine.example/stop_delivery",
                    &[("data-confirm", "Are you sure?"), ("data-method", "post")],
                ),
            }),
            purge_link: None,
        })
    };
    assert_eq!(healthy(true, false, ""), cases["show_healthy"].body);
    assert_eq!(healthy(false, false, ""), cases["show_no_dashboard"].body);

    let allow_link = format!(
        "{}\n",
        button(
            "Allow federation with domain",
            "/admin/domain_allows",
            &[("rel", "nofollow"), ("data-method", "post")]
        )
    );
    assert_eq!(
        healthy(true, true, &allow_link),
        cases["show_limited_federation"].body
    );

    assert_eq!(
        show::render(&show::Show {
            locale: "en",
            domain: "unknown.example",
            persisted: false,
            can_view_dashboard: true,
            dashboard: "",
            limited_federation: false,
            policy_list: None,
            moderation_subscription_link: None,
            advisories: None,
            private_comment: None,
            public_comment: None,
            domain_block_links: &add_block("unknown.example"),
            domain_allow_links: "",
            action_logs: &[],
            view_all_logs_link: "",
            notes: &[],
            note_form_url: "/admin/instances/unknown.example/moderation_notes",
            authenticity_token: None,
            note_content: None,
            note_autofocus: false,
            note_error_messages: "",
            note_errors: &none,
            availability: &[],
            delivery: None,
            purge_link: None,
        }),
        cases["show_unknown"].body
    );

    let listed_block_links = format!(
        "{}\n{}\n",
        button("Edit domain block", "/admin/domain_blocks/10/edit", &[]),
        button(
            "Undo domain block",
            "/admin/domain_blocks/10",
            &[("data-confirm", "Are you sure?"), ("data-method", "delete")]
        ),
    );
    let dashboard = dashboard_for("listed.example");
    let routes = Routes::new("cb6e6126.ngrok.io", true);
    let material_symbol =
        |icon: &str| format!("<svg role=\"img\" class=\"icon material-{icon}\"></svg> ");
    let listed = |can_view_dashboard: bool, subscription_link: Option<&str>| {
        let advisories =
            moderation_suggestions::render(&moderation_suggestions::ModerationSuggestions {
                locale: "en",
                routes: &routes,
                advisories: &[moderation_suggestions::AdvisoryEntry {
                    action: "reject",
                    subscription: Some(moderation_suggestions::Subscription {
                        id: 4,
                        name: Some("Shared <list>"),
                    }),
                }],
                suggestions: &[],
                can_apply: can_view_dashboard,
                material_symbol: &material_symbol,
            })
            .expect("advisories render");
        show::render(&show::Show {
            locale: "en",
            domain: "listed.example",
            persisted: true,
            can_view_dashboard,
            dashboard: &dashboard,
            limited_federation: false,
            policy_list: Some("<span class=\"policy\">POLICY(10)</span>"),
            moderation_subscription_link: subscription_link,
            advisories: Some(&advisories),
            private_comment: Some("from a list"),
            public_comment: Some("spam"),
            domain_block_links: &listed_block_links,
            domain_allow_links: "",
            action_logs: &[],
            view_all_logs_link: "",
            notes: &[],
            note_form_url: "/admin/instances/listed.example/moderation_notes",
            authenticity_token: None,
            note_content: None,
            note_autofocus: false,
            note_error_messages: "",
            note_errors: &none,
            availability: &availability(),
            delivery: Some(&Delivery::Healthy {
                stop_link: &plain_link(
                    "Stop delivery",
                    "/admin/instances/listed.example/stop_delivery",
                    &[("data-confirm", "Are you sure?"), ("data-method", "post")],
                ),
            }),
            purge_link: None,
        })
    };
    assert_eq!(
        listed(
            true,
            Some("<a href=\"/admin/moderation_subscriptions/4\">Shared &lt;list&gt;</a>")
        ),
        cases["show_moderation_subscription"].body
    );
    assert_eq!(
        listed(false, None),
        cases["show_moderation_subscription_disabled"].body
    );
}
