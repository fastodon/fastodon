use std::collections::HashMap;

use mastodon::app::views::admin::invites::index::{self, Index};
use mastodon::app::views::admin::invites::invite::{self, Invite, Status};
use mastodon::app::views::invites::form::{self, FormFields};
use mastodon::vendor::simple_form::{self, Form, Record};

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    page_title: String,
}

fn oracle() -> HashMap<String, Page> {
    serde_json::from_str(include_str!("fixtures/admin_invites.json")).expect("fixture parses")
}

const CLOSE_SYMBOL: &str = "<svg class=\"icon material-close\" role=\"img\"></svg> ";
const AVATAR: &str = "/avatars/original/missing.png";

fn copy_input(code: &str) -> String {
    format!(
        "<input type=\"text\" class=\"input-copy__wrapper__input\" readonly \
         value=\"https://cb6e6126.ngrok.io/invite/{code}\" />"
    )
}

fn delete_link(id: i64) -> String {
    format!(
        "<a class=\"table-action-link\" rel=\"nofollow\" data-method=\"delete\" \
         href=\"/admin/invites/{id}\">{CLOSE_SYMBOL}Deactivate</a>"
    )
}

fn row(
    id: i64,
    code: &str,
    uses: i64,
    max_uses: Option<i64>,
    status: Status,
    expires: Option<(&str, &str)>,
    can_destroy: bool,
) -> String {
    let link = if can_destroy {
        delete_link(id)
    } else {
        String::new()
    };
    invite::render(&Invite {
        locale: "en",
        id,
        copy_input: &copy_input(code),
        username: "alice",
        avatar_url: AVATAR,
        uses,
        max_uses,
        assets: crate::support::views::assets_class_first(),
        status,
        expires_at: expires,
        delete_link: &link,
    })
}

fn filter_links() -> Vec<String> {
    vec![
        "<a href=\"/admin/invites?\">All</a>".to_owned(),
        "<a href=\"/admin/invites?available=1\">Available</a>".to_owned(),
        "<a href=\"/admin/invites?expired=1\">Expired</a>".to_owned(),
    ]
}

#[test]
fn the_admin_invites_index_matches_the_haml_oracle() {
    let cases = oracle();

    let fields = form::render(&FormFields {
        locale: "en",
        max_uses: None,
        expires_in: None,
        autofollow: false,
        error_messages: "",
    });
    let form_html = simple_form::form_for(
        &Form {
            record: Record::Model {
                dom_class: mastodon::app::views::invites::DOM_CLASS,
                persisted_id: None,
            },
            as_name: None,
            url: "/admin/invites",
            html: Vec::new(),
            authenticity_token: None,
        },
        &format!("{fields}\n"),
    );

    let expires = ("2099-01-01T12:00:00Z", "Jan 01, 2099, 12:00");
    let items = vec![
        row(
            1,
            "ABCD1234",
            2,
            Some(10),
            Status::Valid,
            Some(expires),
            true,
        ),
        row(2, "EFGH5678", 0, None, Status::Valid, None, true),
        row(3, "IJKL9012", 5, Some(5), Status::Expired, None, true),
        row(4, "MNOP3456", 5, Some(5), Status::Invalid, None, true),
    ];

    let full = &cases["index"];
    assert_eq!(index::page_title("en"), full.page_title);
    assert_eq!(
        index::render(&Index {
            locale: "en",
            filter_links: &filter_links(),
            prompt: true,
            form: &form_html,
            items: &items,
            pagination: "<!-- pagination -->",
            deactivate_all_link:
                "<a data-confirm=\"Are you sure?\" class=\"button\" rel=\"nofollow\" \
                 data-method=\"post\" href=\"/admin/invites/deactivate_all\">Deactivate all</a>",
        }),
        full.body
    );

    let read_only = vec![row(
        1,
        "ABCD1234",
        2,
        Some(10),
        Status::Valid,
        Some(expires),
        false,
    )];
    assert_eq!(
        index::render(&Index {
            locale: "en",
            filter_links: &filter_links(),
            prompt: false,
            form: "",
            items: &read_only,
            pagination: "<!-- pagination -->",
            deactivate_all_link: "",
        }),
        cases["index_read_only"].body
    );
}
