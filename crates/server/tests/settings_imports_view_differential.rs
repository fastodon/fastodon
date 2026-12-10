use std::collections::HashMap;

use mastodon::app::views::settings::imports::index::{self, Index, Recent};
use mastodon::app::views::settings::imports::show::{self, Show};

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    page_title: String,
}

fn oracle() -> HashMap<String, Page> {
    serde_json::from_str(include_str!("fixtures/settings_imports.json")).expect("fixture parses")
}

fn at(seconds: i64) -> chrono::NaiveDateTime {
    chrono::DateTime::from_timestamp(seconds, 0)
        .expect("timestamp")
        .naive_utc()
}

fn index_view<'a>(recent: &'a [Recent<'a>]) -> Index<'a> {
    Index {
        locale: "en",
        url: "/settings/imports",
        authenticity_token: None,
        selected_type: None,
        mode: "merge",
        data_errors: &[],
        recent,
    }
}

fn show_view<'a>() -> Show<'a> {
    Show {
        locale: "en",
        import_type: "following",
        likely_mismatched: false,
        missing_status: false,
        overwrite: false,
        original_filename: "follows.csv",
        total_items: 10,
        cancel_path: "/settings/imports/1",
        confirm_path: "/settings/imports/1/confirm",
    }
}

#[test]
fn the_settings_imports_pages_match_the_haml_oracle() {
    let cases = oracle();

    let page = &cases["index"];
    assert_eq!(index::page_title("en"), page.page_title);
    assert_eq!(index::render(&index_view(&[])), page.body);

    let unconfirmed = "<a href=\"/settings/imports/1\">Unconfirmed</a>";
    let finished = "Finished";
    let csv_failures = "<a href=\"/settings/imports/2/failures.csv\">2</a>";
    let json_failures = "<a href=\"/settings/imports/3/failures.json\">1</a>";
    let recent = vec![
        Recent {
            dom_id: "bulk_import_1".to_owned(),
            type_name: "Following list",
            state_link: unconfirmed,
            imported_items: 0,
            total_items: 10,
            created_at: at(1_700_000_000),
            failures: "",
        },
        Recent {
            dom_id: "bulk_import_2".to_owned(),
            type_name: "Blocking list",
            state_link: finished,
            imported_items: 8,
            total_items: 10,
            created_at: at(1_700_003_600),
            failures: csv_failures,
        },
        Recent {
            dom_id: "bulk_import_3".to_owned(),
            type_name: "Filters",
            state_link: finished,
            imported_items: 4,
            total_items: 4,
            created_at: at(1_700_007_200),
            failures: json_failures,
        },
    ];
    assert_eq!(
        index::render(&index_view(&recent)),
        cases["index_recent"].body
    );

    let detail = &cases["show"];
    assert_eq!(show::page_title("en", "following"), detail.page_title);
    assert_eq!(show::render(&show_view()), detail.body);

    assert_eq!(
        show::render(&Show {
            import_type: "blocking",
            overwrite: true,
            original_filename: "blocks.csv",
            cancel_path: "/settings/imports/2",
            confirm_path: "/settings/imports/2/confirm",
            ..show_view()
        }),
        cases["show_overwrite"].body
    );

    assert_eq!(
        show::render(&Show {
            likely_mismatched: true,
            missing_status: true,
            original_filename: "x.csv",
            total_items: 3,
            cancel_path: "/settings/imports/4",
            confirm_path: "/settings/imports/4/confirm",
            ..show_view()
        }),
        cases["show_warnings"].body
    );
}
