use crate::support::views::assets;
use std::collections::HashMap;

use mastodon::models::status::Visibility;

use mastodon::app::views::admin::accounts::account as account_view;
use mastodon::app::views::admin::collections::{
    index as collections_index, show as collections_show,
};
use mastodon::app::views::admin::shared::{
    collection as collection_view, collection_batch_row, status as status_view, status_batch_row,
    status_content,
};
use mastodon::app::views::admin::status_edits::status_edit;
use mastodon::app::views::admin::statuses::{
    index as statuses_index, show as statuses_show, BATCH_OBJECT_NAME,
};

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    page_title: String,
    heading_actions: String,
}

fn oracle() -> HashMap<String, Page> {
    serde_json::from_str(include_str!("fixtures/admin_status_pages.json")).expect("fixture parses")
}

const CREATED_ISO: &str = "2023-11-14T22:13:20Z";
const CREATED_LABEL: &str = "Nov 14, 2023, 22:13";
const EDITED_ISO: &str = "2023-11-16T02:00:00Z";
const EDITED_LABEL: &str = "Nov 16, 2023, 02:00";
const COLLECTION_BATCH: &str = "admin_collection_batch_action";
const NOTHING_HERE: &str = "<div class=\"nothing-here nothing-here--under-tabs\">NOTHING</div>";
const PAGINATION: &str = "<!-- pagination -->";

fn content(body: &str) -> String {
    status_content::render(&status_content::StatusContent {
        locale: "en",
        spoiler_present: false,
        spoiler_html: "",
        content_html: &format!("<p>{body}</p>"),
        attachments: "",
    })
}

fn meta(id: i64, edited: bool, application: Option<&'static str>) -> status_view::Meta<'static> {
    let path: &'static str = Box::leak(format!("/admin/accounts/1/statuses/{id}").into_boxed_str());
    let history: &'static str = Box::leak(format!("{path}#history").into_boxed_str());
    let url: &'static str = Box::leak(format!("https://example.test/@alice/{id}").into_boxed_str());

    status_view::Meta {
        can_show: true,
        current_page: false,
        status_path: path,
        created_at_iso8601: CREATED_ISO,
        created_at_label: CREATED_LABEL,
        edited: edited.then_some(status_view::Edited {
            iso8601: EDITED_ISO,
            label: EDITED_LABEL,
            history_path: history,
            current_page: false,
        }),
        discarded: false,
        application_name: application,
        visibility: Some(Visibility::Public),
        sensitive: false,
        public_url: Some(url),
    }
}

fn plain_status(id: i64, body: &str) -> String {
    status_view::render(&status_view::Status {
        locale: "en",
        assets: assets(),
        classnames: None,
        prepend: None,
        info: None,
        content: &content(body),
        meta: Some(meta(id, false, None)),
    })
}

fn status_rows() -> String {
    [(101, "Hello world"), (102, "Second")]
        .iter()
        .map(|(id, body)| {
            status_batch_row::render(&status_batch_row::StatusBatchRow {
                object_name: BATCH_OBJECT_NAME,
                id: *id,
                status: &plain_status(*id, body),
            })
        })
        .collect()
}

fn statuses_index_view(rows: &str) -> statuses_index::Index<'_> {
    statuses_index::Index {
        locale: "en",
        all_link: "<a href=\"?\">All</a>",
        media_link: "<a href=\"?media=true\">With media</a>",
        back_path: "/admin/accounts/1",
        report_id: None,
        batch_path: "/admin/accounts/1/statuses/batch",
        authenticity_token: None,
        page: "1",
        carried: &[],
        assets: assets(),
        rows,
        empty: false,
        nothing_here: NOTHING_HERE,
        pagination: PAGINATION,
    }
}

#[test]
fn the_admin_statuses_index_matches_the_haml_oracle() {
    let cases = oracle();
    let rows = status_rows();

    let plain = cases.get("statuses_index").expect("case");
    assert_eq!(
        statuses_index::render(&statuses_index_view(&rows)),
        plain.body
    );
    assert_eq!(statuses_index::page_title("en", "alice"), plain.page_title);
    assert_eq!(plain.heading_actions, "");

    let empty = cases.get("statuses_index_empty").expect("case");
    assert_eq!(
        statuses_index::render(&statuses_index::Index {
            empty: true,
            ..statuses_index_view("")
        }),
        empty.body
    );

    let carried = vec![
        ("media".to_owned(), "true".to_owned()),
        ("report_id".to_owned(), "42".to_owned()),
    ];
    let report = cases.get("statuses_index_report").expect("case");
    assert_eq!(
        statuses_index::render(&statuses_index::Index {
            report_id: Some("42"),
            carried: &carried,
            page: "3",
            back_path: "/admin/reports/42",
            ..statuses_index_view(&rows)
        }),
        report.body
    );
}

#[test]
fn the_admin_statuses_show_matches_the_haml_oracle() {
    let cases = oracle();

    let plain = cases.get("statuses_show").expect("case");
    let account_link =
        "<a class=\"name-tag\" title=\"alice\" href=\"/admin/accounts/1\">NAMETAG(alice)</a>";
    assert_eq!(
        statuses_show::render(&statuses_show::Show {
            locale: "en",
            account_link,
            reply_link: None,
            application_name: "",
            language_name: "Lang(en)",
            visibility_name: "Public",
            trend: None,
            reblogs_count: "3",
            quotes_count: "1",
            favourites_count: "7",
            status: &plain_status(110, "Hello world"),
            edits: "",
            has_edits: false,
        }),
        plain.body
    );
    assert_eq!(statuses_show::page_title("en", "alice"), plain.page_title);
    assert_eq!(
        statuses_show::heading_actions(&statuses_show::HeadingActions {
            locale: "en",
            batch_path: "/admin/accounts/1/statuses/batch",
            authenticity_token: None,
            status_id: 110,
            assets: assets(),
            public_url: "https://example.test/@alice/110",
        }),
        plain.heading_actions
    );

    let full = cases.get("statuses_show_full").expect("case");
    let reply_status = status_view::render(&status_view::Status {
        locale: "en",
        assets: assets(),
        classnames: None,
        prepend: Some(status_view::Prepend::Reply {
            acct_link: "<a class=\"inline-name-tag\" title=\"bob@remote.example\" href=\"/admin/accounts/9/statuses/55\">@bob</a>",
        }),
        info: None,
        content: &content("Hello world"),
        meta: Some(meta(111, true, Some("Test App"))),
    });
    let edits: String = [
        (
            true,
            CREATED_ISO,
            CREATED_LABEL,
            content("Original body"),
            false,
        ),
        (
            false,
            EDITED_ISO,
            EDITED_LABEL,
            status_content::render(&status_content::StatusContent {
                locale: "en",
                spoiler_present: true,
                spoiler_html: "CW",
                content_html: "<p>Changed body</p>",
                attachments: "",
            }),
            true,
        ),
    ]
    .iter()
    .map(|(first, iso, label, body, sensitive)| {
        status_edit::render(&status_edit::StatusEdit {
            locale: "en",
            first: *first,
            created_at_iso8601: iso,
            created_at_label: label,
            content: body,
            sensitive: *sensitive,
            assets: assets(),
        })
    })
    .collect();

    assert_eq!(
        statuses_show::render(&statuses_show::Show {
            locale: "en",
            account_link,
            reply_link: Some("<a class=\"name-tag\" title=\"bob@remote.example\" href=\"/admin/accounts/9/statuses/55\">NAMETAG(bob)</a>"),
            application_name: "Test App",
            language_name: "Lang(en)",
            visibility_name: "Public",
            trend: Some(statuses_show::Trend::Allowed {
                score: "12.5",
                rank: 3,
            }),
            reblogs_count: "3",
            quotes_count: "1",
            favourites_count: "7",
            status: &reply_status,
            edits: &edits,
            has_edits: true,
        }),
        full.body
    );

    let pending = cases.get("statuses_show_pending_trend").expect("case");
    assert_eq!(
        statuses_show::render(&statuses_show::Show {
            locale: "en",
            account_link,
            reply_link: None,
            application_name: "",
            language_name: "None",
            visibility_name: "Public",
            trend: Some(statuses_show::Trend::PendingReview),
            reblogs_count: "3",
            quotes_count: "1",
            favourites_count: "7",
            status: &plain_status(112, "Hello world"),
            edits: "",
            has_edits: false,
        }),
        pending.body
    );

    let rejected = cases.get("statuses_show_rejected_trend").expect("case");
    assert_eq!(
        statuses_show::render(&statuses_show::Show {
            locale: "en",
            account_link,
            reply_link: None,
            application_name: "",
            language_name: "Lang(en)",
            visibility_name: "Public",
            trend: Some(statuses_show::Trend::NotAllowed),
            reblogs_count: "3",
            quotes_count: "1",
            favourites_count: "7",
            status: &plain_status(113, "Hello world"),
            edits: "",
            has_edits: false,
        }),
        rejected.body
    );
}

fn collection(id: i64, name: &str, description: &str, count: i64) -> String {
    collection_view::render(&collection_view::Collection {
        locale: "en",
        tag: None,
        name,
        description,
        can_show: true,
        current_page: false,
        admin_path: &format!("/admin/accounts/1/collections/{id}"),
        created_at_iso8601: CREATED_ISO,
        created_at_label: CREATED_LABEL,
        sensitive: false,
        accepted_items_count: count,
        assets: assets(),
        public_path: &format!("/collections/{id}"),
    })
}

#[test]
fn the_admin_collections_index_matches_the_haml_oracle() {
    let cases = oracle();

    let rows: String = [
        (7, "My collection", "A description", 2),
        (8, "Empty", "Nothing", 0),
    ]
    .iter()
    .map(|(id, name, description, count)| {
        collection_batch_row::render(&collection_batch_row::CollectionBatchRow {
            object_name: COLLECTION_BATCH,
            id: *id,
            collection: &collection(*id, name, description, *count),
        })
    })
    .collect();

    let plain = cases.get("collections_index").expect("case");
    assert_eq!(
        collections_index::render(&collections_index::Index {
            locale: "en",
            all_link: "<a href=\"?\">All</a>",
            back_path: "/admin/accounts/1",
            report_id: None,
            batch_path: "/admin/accounts/1/collections/batch",
            authenticity_token: None,
            page: "1",
            assets: assets(),
            rows: &rows,
            empty: false,
            nothing_here: NOTHING_HERE,
            pagination: PAGINATION,
        }),
        plain.body
    );
    assert_eq!(
        collections_index::page_title("en", "alice"),
        plain.page_title
    );

    let empty = cases.get("collections_index_empty").expect("case");
    assert_eq!(
        collections_index::render(&collections_index::Index {
            locale: "en",
            all_link: "<a href=\"?\">All</a>",
            back_path: "/admin/accounts/1",
            report_id: None,
            batch_path: "/admin/accounts/1/collections/batch",
            authenticity_token: None,
            page: "1",
            assets: assets(),
            rows: "",
            empty: true,
            nothing_here: NOTHING_HERE,
            pagination: PAGINATION,
        }),
        empty.body
    );

    let report_rows = collection_batch_row::render(&collection_batch_row::CollectionBatchRow {
        object_name: COLLECTION_BATCH,
        id: 7,
        collection: &collection(7, "My collection", "A description", 2),
    });
    let report = cases.get("collections_index_report").expect("case");
    assert_eq!(
        collections_index::render(&collections_index::Index {
            locale: "en",
            all_link: "<a href=\"?\">All</a>",
            back_path: "/admin/reports/42",
            report_id: Some("42"),
            batch_path: "/admin/accounts/1/collections/batch",
            authenticity_token: None,
            page: "2",
            assets: assets(),
            rows: &report_rows,
            empty: false,
            nothing_here: NOTHING_HERE,
            pagination: PAGINATION,
        }),
        report.body
    );
}

#[test]
fn the_admin_collections_show_matches_the_haml_oracle() {
    let cases = oracle();

    let accounts = [
        account_view::Account {
            locale: "en",
            id: 2,
            selectable: false,
            unavailable: false,
            user_pending: false,
            user_unconfirmed: false,
            local: false,
            account_link:
                "<a class=\"name-tag\" title=\"bob@remote.example\" href=\"/admin/accounts/2\">ACCOUNT(bob)</a>",
            statuses_count: 5,
            followers_count: 6,
            timestamp: "<time class=\"time-ago\">Nov 14</time>",
            email_link: None,
            ip: "",
            invite_request_text: None,
            friendly_statuses_count: "5",
            friendly_followers_count: "6",
        },
        account_view::Account {
            locale: "en",
            id: 3,
            selectable: false,
            unavailable: false,
            user_pending: true,
            user_unconfirmed: false,
            local: true,
            account_link:
                "<a class=\"name-tag\" title=\"carol\" href=\"/admin/accounts/3\">ACCOUNT(carol)</a>",
            statuses_count: 0,
            followers_count: 0,
            timestamp: "<time class=\"time-ago\">Nov 14</time>",
            email_link: Some(
                "<a title=\"carol@example.com\" href=\"/admin/accounts?email=%25%40example.com\">example.com</a>",
            ),
            ip: "198.51.100.0",
            invite_request_text: Some("Let me in"),
            friendly_statuses_count: "0",
            friendly_followers_count: "0",
        },
    ]
    .iter()
    .map(account_view::render)
    .collect::<String>();

    let full = cases.get("collections_show").expect("case");
    assert_eq!(
        collections_show::render(&collections_show::Show {
            locale: "en",
            collection: &collection(7, "My collection", "A description", 2),
            accounts: &accounts,
            empty: false,
            nothing_here: NOTHING_HERE,
        }),
        full.body
    );
    assert_eq!(collections_show::page_title("en", "alice"), full.page_title);
    assert_eq!(
        collections_show::heading_actions("en", "/collections/7"),
        full.heading_actions
    );

    let empty = cases.get("collections_show_empty").expect("case");
    assert_eq!(
        collections_show::render(&collections_show::Show {
            locale: "en",
            collection: &collection(8, "Empty", "Nothing", 0),
            accounts: "",
            empty: true,
            nothing_here: NOTHING_HERE,
        }),
        empty.body
    );
    assert_eq!(
        collections_show::heading_actions("en", "/collections/8"),
        empty.heading_actions
    );
}
