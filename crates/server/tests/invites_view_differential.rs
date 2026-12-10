use std::collections::HashMap;

use mastodon::app::views::invites::form::{self, FormFields};
use mastodon::app::views::invites::index::{self, Index};
use mastodon::app::views::invites::invite::{self, Invite};
use mastodon::vendor::simple_form::{self, Form, Record};

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    page_title: String,
}

fn oracle() -> HashMap<String, Page> {
    serde_json::from_str(include_str!("fixtures/invites.json")).expect("fixture parses")
}

const CLOSE_SYMBOL: &str = "<svg role=\"img\" class=\"icon material-close\"></svg> ";

fn copy_input(code: &str) -> String {
    format!(
        "<input type=\"text\" class=\"input-copy__wrapper__input\" readonly \
         value=\"https://cb6e6126.ngrok.io/invite/{code}\" />"
    )
}

fn delete_link(id: i64) -> String {
    format!(
        "<a class=\"table-action-link\" rel=\"nofollow\" data-method=\"delete\" \
         href=\"/invites/{id}\">{CLOSE_SYMBOL}Deactivate</a>"
    )
}

fn row(
    id: i64,
    code: &str,
    uses: i64,
    max_uses: Option<i64>,
    valid_for_use: bool,
    expires_at: Option<(&str, &str)>,
) -> String {
    let delete_link = if valid_for_use {
        delete_link(id)
    } else {
        String::new()
    };
    invite::render(&Invite {
        locale: "en",
        id,
        copy_input: &copy_input(code),
        uses,
        max_uses,
        assets: crate::support::views::assets(),
        valid_for_use,
        expires_at,
        delete_link: &delete_link,
    })
}

fn form(fields: &FormFields<'_>) -> String {
    let body = format!("{}\n", form::render(fields));
    simple_form::form_for(
        &Form {
            record: Record::Model {
                dom_class: mastodon::app::views::invites::DOM_CLASS,
                persisted_id: None,
            },
            as_name: None,
            url: "/invites",
            html: Vec::new(),
            authenticity_token: None,
        },
        &body,
    )
}

#[test]
fn the_public_invites_index_matches_the_haml_oracle() {
    let cases = oracle();
    let expires = ("2099-01-01T12:00:00Z", "Jan 01, 2099, 12:00");
    let items = vec![
        row(1, "ABCD1234", 2, Some(10), true, Some(expires)),
        row(2, "EFGH5678", 0, None, true, None),
        row(3, "JKLM2345", 5, Some(5), false, None),
    ];
    let page = &cases["index"];
    assert_eq!(index::page_title("en"), page.page_title);
    assert_eq!(
        index::render(&Index {
            locale: "en",
            form: &form(&FormFields {
                locale: "en",
                max_uses: None,
                expires_in: None,
                autofollow: false,
                error_messages: "",
            }),
            items: &items,
        }),
        page.body
    );

    let invalid_items = vec![row(1, "ABCD1234", 2, Some(10), true, Some(expires))];
    assert_eq!(
        index::render(&Index {
            locale: "en",
            form: &form(&FormFields {
                locale: "en",
                max_uses: Some(25),
                expires_in: Some(3600),
                autofollow: true,
                error_messages: "<div class=\"flash-message alert\">\n<strong>Something isn&#39;t quite right yet! Please review the error below</strong>\n</div>\n",
            }),
            items: &invalid_items,
        }),
        cases["invalid"].body
    );
}
