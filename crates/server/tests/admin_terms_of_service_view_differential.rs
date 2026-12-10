use crate::support::views::assets_class_first;
use std::collections::HashMap;

use mastodon::app::views::admin::terms_of_service as tos;
use mastodon::app::views::admin::terms_of_service::drafts::show as draft_show;
use mastodon::app::views::admin::terms_of_service::generates::show as generate_show;
use mastodon::app::views::admin::terms_of_service::histories::show as history_show;
use mastodon::app::views::admin::terms_of_service::index::{self, Index, Live};
use mastodon::app::views::admin::terms_of_service::links::{self, Links};
use mastodon::app::views::admin::terms_of_service::previews::show as preview_show;

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    page_title: String,
    heading: String,
    heading_actions: String,
}

fn oracle() -> HashMap<String, Page> {
    serde_json::from_str(include_str!("fixtures/admin_terms_of_service.json"))
        .expect("fixture parses")
}

fn nav(path: &str) -> String {
    links::render(&Links {
        locale: "en",
        current_path: path,
        index_path: "/admin/terms_of_service",
        draft_path: "/admin/terms_of_service/draft",
        history_path: "/admin/terms_of_service/history",
        assets: assets_class_first(),
    })
}

/// The controller's `tag.time(l(date), class: 'formatted', datetime: date.iso8601)`.
fn time_tag(iso: &str) -> String {
    let date = chrono::NaiveDate::parse_from_str(iso, "%Y-%m-%d").expect("date");
    mastodon::app::controllers::admin::terms_of_service_controller::time_tag(date, "en")
}

fn months() -> Vec<String> {
    [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect()
}

#[test]
fn the_admin_terms_of_service_pages_match_the_haml_oracle() {
    let cases = oracle();

    let published = time_tag("2023-11-14");
    let notify_link =
        "<a class=\"link-button\" href=\"/admin/terms_of_service/7/preview\">Notify users</a>";
    let create_link = "<a class=\"button\" href=\"/admin/terms_of_service/draft\">Use your own</a>";

    let page = &cases["index"];
    assert_eq!(index::page_title("en"), page.page_title);
    assert_eq!(
        tos::heading("en", &nav("/admin/terms_of_service")),
        page.heading
    );
    assert_eq!(
        index::render(&Index {
            locale: "en",
            live: Some(Live {
                effective: true,
                effective_time: None,
                published_time: &published,
                notified_time: None,
                notify_link,
                text_html: "<p>Terms body</p>",
                changelog_html: "<p>What changed</p>",
            }),
            create_link,
        }),
        page.body
    );

    let effective = time_tag("2030-06-01");
    assert_eq!(
        index::render(&Index {
            locale: "en",
            live: Some(Live {
                effective: false,
                effective_time: Some(&effective),
                published_time: &published,
                notified_time: Some(&published),
                notify_link,
                text_html: "<p>Terms body</p>",
                changelog_html: "<p>What changed</p>",
            }),
            create_link,
        }),
        cases["index_pending"].body
    );

    assert_eq!(
        index::render(&Index {
            locale: "en",
            live: None,
            create_link,
        }),
        cases["index_empty"].body
    );

    let history = &cases["history"];
    assert_eq!(history_show::page_title("en"), history.page_title);
    assert_eq!(
        history_show::render(&history_show::Show {
            locale: "en",
            entries: &[
                history_show::Entry {
                    published_label: "Nov 14, 2023",
                    version_path: Some("/terms-of-service/2024-01-05"),
                    changelog_html: "<p>What changed</p>",
                },
                history_show::Entry {
                    published_label: "Nov 14, 2023",
                    version_path: Some("/terms-of-service/2030-06-01"),
                    changelog_html: "<p>What changed</p>",
                },
            ],
        }),
        history.body
    );

    assert_eq!(
        history_show::render(&history_show::Show {
            locale: "en",
            entries: &[],
        }),
        cases["history_empty"].body
    );

    let preview = &cases["preview"];
    assert_eq!(preview_show::page_title("en"), preview.page_title);
    assert_eq!(
        tos::back_link("en", assets_class_first(), "/admin/terms_of_service"),
        preview.heading_actions
    );
    assert_eq!(
        preview_show::render(&preview_show::Show {
            locale: "en",
            user_count: 1234,
            display_count: "1234",
            published_date: "Nov 14, 2023",
            changelog_html: "<p>What changed</p>",
            test_link: "<a class=\"button button-secondary\" rel=\"nofollow\" \
                        data-method=\"post\" href=\"/admin/terms_of_service/7/test\">\
                        Send preview to admin@example.test</a>",
            distribution_link: "<a class=\"button\" data-confirm=\"Are you sure?\" \
                                rel=\"nofollow\" data-method=\"post\" \
                                href=\"/admin/terms_of_service/7/distribution\">\
                                Send 1234 emails</a>",
        }),
        preview.body
    );

    let draft = &cases["draft"];
    assert_eq!(draft_show::page_title("en"), draft.page_title);
    assert_eq!(
        draft_show::render(&draft_show::Show {
            locale: "en",
            url: "/admin/terms_of_service/draft",
            authenticity_token: None,
            persisted_id: None,
            error_messages: "<div class=\"errors-stub\"></div>\n",
            text: Some("Draft body"),
            changelog: Some("Draft changes"),
            effective_date: Some((2026, 8, 17)),
            start_year: 2026,
            end_year: 2031,
            month_names: &months(),
        }),
        draft.body
    );

    let generate = &cases["generate"];
    assert_eq!(generate_show::page_title("en"), generate.page_title);
    assert_eq!(
        tos::back_link("en", assets_class_first(), "/admin/terms_of_service"),
        generate.heading_actions
    );
    let values: Vec<(String, Option<String>)> = generate_show::VARIABLES
        .iter()
        .map(|key| {
            let value = match *key {
                "domain" => Some("local.example".to_owned()),
                "admin_email" => Some("admin@example.test".to_owned()),
                _ => None,
            };
            ((*key).to_owned(), value)
        })
        .collect();
    assert_eq!(
        generate_show::render(&generate_show::Show {
            locale: "en",
            url: "/admin/terms_of_service/generate",
            authenticity_token: None,
            error_messages: "<div class=\"errors-stub\"></div>\n",
            values: &values,
        }),
        generate.body
    );
}
