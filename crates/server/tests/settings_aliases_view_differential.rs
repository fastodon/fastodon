use std::collections::HashMap;

use mastodon::app::views::settings::aliases::index::{self, Entry, Index};

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    page_title: String,
}

fn oracle() -> HashMap<String, Page> {
    serde_json::from_str(include_str!("fixtures/settings_aliases.json")).expect("fixture parses")
}

const ERROR_MESSAGES: &str = "<div class=\"errors-stub\"></div>\n";

fn delete_link(id: i64) -> String {
    format!(
        "<a data-method=\"delete\" class=\"table-action-link\" href=\"/settings/aliases/{id}\">\
         <svg class=\"icon material-delete\" role=\"img\"></svg> Unlink alias</a>"
    )
}

#[test]
fn the_settings_aliases_index_matches_the_haml_oracle() {
    let cases = oracle();

    let empty = &cases["index_empty"];
    assert_eq!(index::page_title("en"), empty.page_title);
    assert_eq!(
        index::render(&Index {
            locale: "en",
            url: "/settings/aliases",
            authenticity_token: None,
            error_messages: ERROR_MESSAGES,
            acct: "",
            acct_errors: &[],
            entries: &[],
        }),
        empty.body
    );

    let first = delete_link(2);
    let second = delete_link(1);
    assert_eq!(
        index::render(&Index {
            locale: "en",
            url: "/settings/aliases",
            authenticity_token: None,
            error_messages: ERROR_MESSAGES,
            acct: "",
            acct_errors: &[],
            entries: &[
                Entry {
                    pretty_acct: "alice@example.com",
                    delete_link: &first,
                },
                Entry {
                    pretty_acct: "bob@example.org",
                    delete_link: &second,
                },
            ],
        }),
        cases["index"].body
    );

    assert_eq!(
        index::render(&Index {
            locale: "en",
            url: "/settings/aliases",
            authenticity_token: None,
            error_messages: ERROR_MESSAGES,
            acct: "nope@",
            acct_errors: &["not found".to_owned()],
            entries: &[],
        }),
        cases["index_errors"].body
    );
}
