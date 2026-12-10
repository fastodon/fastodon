use std::collections::HashMap;

use mastodon::app::views::settings::exports::show::{self, BackupEntry, Row, Show};

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    page_title: String,
}

fn oracle() -> HashMap<String, Page> {
    serde_json::from_str(include_str!("fixtures/settings_exports.json")).expect("fixture parses")
}

fn download(label: &str, href: &str) -> String {
    format!(
        "<a class=\"table-action-link\" href=\"{href}\">\
         <svg class=\"icon material-download\"></svg> {label}</a>"
    )
}

fn at(seconds: i64) -> chrono::NaiveDateTime {
    chrono::DateTime::from_timestamp(seconds, 0)
        .expect("timestamp")
        .naive_utc()
}

fn rows(links: &[String]) -> Vec<Row<'_>> {
    vec![
        Row {
            label_key: "exports.storage",
            value: "1.18 MB".to_owned(),
            link: "",
        },
        Row {
            label_key: "accounts.posts_tab_heading",
            value: "42".to_owned(),
            link: "",
        },
        Row {
            label_key: "admin.accounts.follows",
            value: "7".to_owned(),
            link: &links[0],
        },
        Row {
            label_key: "exports.lists",
            value: "3".to_owned(),
            link: &links[1],
        },
        Row {
            label_key: "admin.accounts.followers",
            value: "11".to_owned(),
            link: "",
        },
        Row {
            label_key: "exports.mutes",
            value: "2".to_owned(),
            link: &links[2],
        },
        Row {
            label_key: "exports.blocks",
            value: "1".to_owned(),
            link: &links[3],
        },
        Row {
            label_key: "exports.domain_blocks",
            value: "4".to_owned(),
            link: &links[4],
        },
        Row {
            label_key: "exports.bookmarks",
            value: "9".to_owned(),
            link: &links[5],
        },
        Row {
            label_key: "exports.custom_filters",
            value: "5".to_owned(),
            link: &links[6],
        },
    ]
}

#[test]
fn the_settings_exports_page_matches_the_haml_oracle() {
    let cases = oracle();

    let links: Vec<String> = [
        ("CSV", "/settings/exports/follows.csv"),
        ("CSV", "/settings/exports/lists.csv"),
        ("CSV", "/settings/exports/mutes.csv"),
        ("CSV", "/settings/exports/blocks.csv"),
        ("CSV", "/settings/exports/domain_blocks.csv"),
        ("CSV", "/settings/exports/bookmarks.csv"),
        ("JSON", "/settings/exports/custom_filters.json"),
    ]
    .into_iter()
    .map(|(label, href)| download(label, href))
    .collect();
    let rows = rows(&links);

    let request =
        "<a class=\"button\" rel=\"nofollow\" data-method=\"post\" href=\"/settings/export\">\
         Request your archive</a>";

    let page = &cases["show"];
    assert_eq!(show::page_title("en"), page.page_title);
    assert_eq!(
        show::render(&Show {
            locale: "en",
            rows: &rows,
            request_link: request,
            backups: &[],
        }),
        page.body
    );

    assert_eq!(
        show::render(&Show {
            locale: "en",
            rows: &rows,
            request_link: "",
            backups: &[],
        }),
        cases["show_no_request"].body
    );

    let routes = mastodon::config::routes::Routes::new("cb6e6126.ngrok.io", true);
    let first = download("Download your archive", &routes.download_backup_url(1));
    let backups = vec![
        BackupEntry {
            created_at: at(1_700_000_000),
            size: Some("965 KB".to_owned()),
            download_link: &first,
        },
        BackupEntry {
            created_at: at(1_700_003_600),
            size: None,
            download_link: "",
        },
    ];
    assert_eq!(
        show::render(&Show {
            locale: "en",
            rows: &rows,
            request_link: request,
            backups: &backups,
        }),
        cases["show_backups"].body
    );
}
