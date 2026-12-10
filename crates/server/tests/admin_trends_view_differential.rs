use crate::support::views::assets;
use std::collections::HashMap;

use mastodon::app::views::admin::trends::links;
use mastodon::app::views::admin::trends::links::preview_card_providers as providers;
use mastodon::app::views::admin::trends::statuses;
use mastodon::app::views::admin::trends::tags;

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    page_title: String,
}

fn oracle() -> HashMap<String, Page> {
    serde_json::from_str(include_str!("fixtures/admin_trends.json")).expect("fixture parses")
}

const NOTHING_HERE: &str = "<div class=\"nothing-here nothing-here--under-tabs\">NOTHING</div>";

fn review_links(pending: i64) -> Vec<String> {
    vec![
        "<a href=\"?\">All</a>".to_owned(),
        "<a href=\"?status=approved\">Approved</a>".to_owned(),
        "<a href=\"?status=rejected\">Rejected</a>".to_owned(),
        format!("<a href=\"?status=pending_review\">Pending ({pending})</a>"),
    ]
}

fn tag_items() -> Vec<String> {
    let tags = [
        tags::tag::Tag {
            locale: "en",
            id: 1,
            formatted_name: "#trending",
            admin_path: "",
            public_path: "",
            accounts_over_week: 42,
            trendable: true,
            requires_review: false,
            decaying: false,
            peaked_on: None,
            score: "12.5",
            rank: 1,
        },
        tags::tag::Tag {
            locale: "en",
            id: 2,
            formatted_name: "#pending",
            admin_path: "",
            public_path: "",
            accounts_over_week: 3,
            trendable: false,
            requires_review: true,
            decaying: false,
            peaked_on: None,
            score: "0",
            rank: 0,
        },
        tags::tag::Tag {
            locale: "en",
            id: 3,
            formatted_name: "#decaying",
            admin_path: "",
            public_path: "",
            accounts_over_week: 9,
            trendable: true,
            requires_review: false,
            decaying: true,
            peaked_on: Some("Nov 14"),
            score: "1.25",
            rank: 7,
        },
        tags::tag::Tag {
            locale: "en",
            id: 4,
            formatted_name: "#rejected",
            admin_path: "",
            public_path: "",
            accounts_over_week: 1,
            trendable: false,
            requires_review: false,
            decaying: false,
            peaked_on: None,
            score: "0",
            rank: 0,
        },
    ];
    tags.iter()
        .map(|tag| {
            let name = tag.formatted_name.trim_start_matches('#');
            tags::tag::render(&tags::tag::Tag {
                admin_path: &format!("/admin/tags/{}", tag.id),
                public_path: &format!("/tags/{name}"),
                ..*tag
            })
        })
        .collect()
}

fn provider_items() -> Vec<String> {
    let rows: [(i64, &str, bool, bool); 3] = [
        (1, "allowed.example", true, false),
        (2, "pending.example", false, true),
        (3, "rejected.example", false, false),
    ];
    rows.iter()
        .map(|(id, domain, trendable, requires_review)| {
            providers::preview_card_provider::render(
                &providers::preview_card_provider::PreviewCardProvider {
                    locale: "en",
                    id: *id,
                    domain,
                    trendable: *trendable,
                    requires_review: *requires_review,
                },
            )
        })
        .collect()
}

fn tags_page(items: &[String], pending: i64, carried: &[(String, String)], page: &str) -> String {
    tags::index::render(&tags::index::Index {
        locale: "en",
        batch_path: "/admin/trends/tags/batch",
        authenticity_token: None,
        page,
        carried,
        review_links: &review_links(pending),
        assets: assets(),
        items,
        nothing_here: NOTHING_HERE,
        pagination: "<!-- pagination -->",
    })
}

fn providers_page(items: &[String], pending: i64, carried: &[(String, String)]) -> String {
    providers::index::render(&providers::index::Index {
        locale: "en",
        batch_path: "/admin/trends/links/preview_card_providers/batch",
        links_path: "/admin/trends/links",
        authenticity_token: None,
        page: "1",
        carried,
        review_links: &review_links(pending),
        assets: assets(),
        items,
        nothing_here: NOTHING_HERE,
        pagination: "<!-- pagination -->",
    })
}

fn card_items() -> Vec<String> {
    vec![
        links::preview_card::render(&links::preview_card::PreviewCard {
            locale: "en",
            id: 1,
            title: "Allowed article",
            url: "https://news.example/a",
            provider_name: Some("News Example"),
            language: Some("en"),
            language_name: Some("Lang(en)"),
            accounts_over_week: 12,
            allowed: true,
            trendable: true,
            requires_review: false,
            decaying: false,
            peaked_on: None,
            score: "5.5",
            rank: 2,
        }),
        links::preview_card::render(&links::preview_card::PreviewCard {
            locale: "en",
            id: 2,
            title: "Pending article",
            url: "https://blog.example/b",
            provider_name: None,
            language: None,
            language_name: None,
            accounts_over_week: 1,
            allowed: false,
            trendable: false,
            requires_review: true,
            decaying: false,
            peaked_on: None,
            score: "0.0",
            rank: 0,
        }),
        links::preview_card::render(&links::preview_card::PreviewCard {
            locale: "en",
            id: 3,
            title: "Decaying article",
            url: "https://old.example/c",
            provider_name: Some("Old Example"),
            language: Some("de"),
            language_name: Some("Lang(de)"),
            accounts_over_week: 7,
            allowed: true,
            trendable: true,
            requires_review: false,
            decaying: true,
            peaked_on: Some("Nov 14"),
            score: "2.0",
            rank: 4,
        }),
    ]
}

fn trending_links() -> Vec<String> {
    vec![
        "<a href=\"?\">All</a>".to_owned(),
        "<a href=\"?trending=allowed\">Only allowed</a>".to_owned(),
    ]
}

fn links_page(
    items: &[String],
    locales: &[(String, String)],
    selected: Option<&str>,
    carried: &[(String, String)],
) -> String {
    links::index::render(&links::index::Index {
        locale: "en",
        search_url: "/admin/trends/links",
        batch_path: "/admin/trends/links/batch",
        providers_path: "/admin/trends/links/publishers",
        authenticity_token: None,
        page: "1",
        carried,
        locales,
        selected_locale: selected,
        trending_links: &trending_links(),
        assets: assets(),
        items,
        nothing_here: NOTHING_HERE,
        pagination: "<!-- pagination -->",
    })
}

fn status_items() -> Vec<String> {
    vec![
        statuses::status::render(&statuses::status::Status {
            locale: "en",
            assets: assets(),
            id: 1,
            account_link: "<a class=\"name-tag\" href=\"/admin/accounts/7\">alice</a>",
            public_url: "https://example.test/@alice/1",
            preview: "Hello world",
            media: &[],
            interactions: 7,
            friendly_interactions: "7",
            account_domain: None,
            language: Some("en"),
            language_name: Some("Lang(en)"),
            trendable: true,
            account_discoverable: true,
            allowed: true,
            requires_review: false,
            score: "9.5",
            rank: 3,
        }),
        statuses::status::render(&statuses::status::Status {
            locale: "en",
            assets: assets(),
            id: 2,
            account_link: "<a class=\"name-tag\" href=\"/admin/accounts/8\">bob</a>",
            public_url: "https://example.test/@bob/2",
            preview: "Look",
            media: &[statuses::status::Media {
                description: Some("A cat"),
                file_name: "cat.png",
            }],
            interactions: 1,
            friendly_interactions: "1",
            account_domain: Some("remote.example"),
            language: None,
            language_name: None,
            trendable: false,
            account_discoverable: false,
            allowed: false,
            requires_review: true,
            score: "0.0",
            rank: 0,
        }),
        statuses::status::render(&statuses::status::Status {
            locale: "en",
            assets: assets(),
            id: 3,
            account_link: "<a class=\"name-tag\" href=\"/admin/accounts/8\">bob</a>",
            public_url: "https://example.test/@bob/3",
            preview: "Hallo",
            media: &[],
            interactions: 1,
            friendly_interactions: "1",
            account_domain: Some("remote.example"),
            language: Some("de"),
            language_name: Some("Lang(de)"),
            trendable: true,
            account_discoverable: false,
            allowed: true,
            requires_review: false,
            score: "1.0",
            rank: 5,
        }),
    ]
}

fn statuses_page(
    items: &[String],
    locales: &[(String, String)],
    selected: Option<&str>,
    carried: &[(String, String)],
) -> String {
    statuses::index::render(&statuses::index::Index {
        locale: "en",
        search_url: "/admin/trends/statuses",
        batch_path: "/admin/trends/statuses/batch",
        authenticity_token: None,
        page: "1",
        carried,
        locales,
        selected_locale: selected,
        locales_disabled: locales.is_empty(),
        trending_links: &trending_links(),
        assets: assets(),
        items,
        nothing_here: NOTHING_HERE,
        pagination: "<!-- pagination -->",
    })
}

#[test]
fn the_admin_trends_views_match_the_haml_oracle() {
    let cases = oracle();

    assert_eq!(
        tags::index::page_title("en"),
        cases["tags_empty"].page_title
    );
    assert_eq!(tags_page(&[], 0, &[], "1"), cases["tags_empty"].body);
    assert_eq!(tags_page(&tag_items(), 1, &[], "1"), cases["tags"].body);
    assert_eq!(
        tags_page(
            &tag_items(),
            1,
            &[("status".to_owned(), "pending_review".to_owned())],
            "2"
        ),
        cases["tags_filtered"].body
    );

    assert_eq!(
        providers::index::page_title("en"),
        cases["providers_empty"].page_title
    );
    assert_eq!(providers_page(&[], 0, &[]), cases["providers_empty"].body);
    assert_eq!(
        providers_page(&provider_items(), 1, &[]),
        cases["providers"].body
    );
    assert_eq!(
        providers_page(
            &provider_items(),
            1,
            &[("status".to_owned(), "approved".to_owned())]
        ),
        cases["providers_filtered"].body
    );

    let locales = vec![
        ("Lang(en)".to_owned(), "en".to_owned()),
        ("Lang(de)".to_owned(), "de".to_owned()),
    ];
    assert_eq!(
        links::index::page_title("en"),
        cases["links_empty"].page_title
    );
    assert_eq!(links_page(&[], &[], None, &[]), cases["links_empty"].body);
    assert_eq!(
        links_page(&card_items(), &locales, None, &[]),
        cases["links"].body
    );
    assert_eq!(
        links_page(
            &card_items(),
            &locales,
            Some("en"),
            &[
                ("trending".to_owned(), "allowed".to_owned()),
                ("locale".to_owned(), "en".to_owned()),
            ]
        ),
        cases["links_filtered"].body
    );

    assert_eq!(
        statuses::index::page_title("en"),
        cases["statuses_empty"].page_title
    );
    assert_eq!(
        statuses_page(&[], &[], None, &[]),
        cases["statuses_empty"].body
    );
    assert_eq!(
        statuses_page(&status_items(), &locales, None, &[]),
        cases["statuses"].body
    );
    assert_eq!(
        statuses_page(
            &status_items(),
            &locales,
            Some("en"),
            &[
                ("trending".to_owned(), "allowed".to_owned()),
                ("locale".to_owned(), "en".to_owned()),
            ]
        ),
        cases["statuses_filtered"].body
    );
}
