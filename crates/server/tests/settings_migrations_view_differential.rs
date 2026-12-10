use std::collections::HashMap;

use mastodon::app::views::settings::migration::redirects::new::{self, New};
use mastodon::app::views::settings::migrations::show::{self, PastMigration, Show};

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    page_title: String,
}

fn oracle() -> HashMap<String, Page> {
    serde_json::from_str(include_str!("fixtures/settings_migrations.json")).expect("fixture parses")
}

const ERROR_MESSAGES: &str = "<div class=\"errors-stub\"></div>\n";

fn at(seconds: i64) -> chrono::NaiveDateTime {
    chrono::DateTime::from_timestamp(seconds, 0)
        .expect("timestamp")
        .naive_utc()
}

fn view<'a>(past: &'a [PastMigration<'a>]) -> Show<'a> {
    Show {
        locale: "en",
        url: "/settings/migration",
        authenticity_token: None,
        error_messages: ERROR_MESSAGES,
        moved_card: None,
        moved_pretty_acct: "",
        cancel_path: "/settings/migration/redirect",
        new_redirect_path: "/settings/migration/redirect/new",
        aliases_path: "/settings/aliases",
        cooldown_days: None,
        with_password: true,
        acct: "",
        acct_errors: &[],
        challenge_errors: &[],
        past,
    }
}

#[test]
fn the_settings_migrations_pages_match_the_haml_oracle() {
    let cases = oracle();

    let page = &cases["show"];
    assert_eq!(show::page_title("en"), page.page_title);
    assert_eq!(show::render(&view(&[])), page.body);

    assert_eq!(
        show::render(&Show {
            cooldown_days: Some(12),
            ..view(&[])
        }),
        cases["show_cooldown"].body
    );

    assert_eq!(
        show::render(&Show {
            with_password: false,
            ..view(&[])
        }),
        cases["show_external"].body
    );

    let card = "<div class=\"card-stub\">bob@example.com</div>\n";
    let link = "<a class=\"name-tag\" href=\"/admin/accounts/9\">bob</a>";
    let past = vec![
        PastMigration {
            acct: "bob@example.com",
            followers_count: 1234,
            created_at: at(1_700_000_000),
            target_link: Some(link),
        },
        PastMigration {
            acct: "gone@example.org",
            followers_count: 5,
            created_at: at(1_690_000_000),
            target_link: None,
        },
    ];
    assert_eq!(
        show::render(&Show {
            moved_card: Some(card),
            moved_pretty_acct: "bob@example.com",
            ..view(&past)
        }),
        cases["show_moved"].body
    );

    let redirect = &cases["new"];
    assert_eq!(new::page_title("en"), redirect.page_title);
    assert_eq!(
        new::render(&New {
            locale: "en",
            url: "/settings/migration/redirect",
            authenticity_token: None,
            error_messages: ERROR_MESSAGES,
            with_password: true,
            acct: None,
            acct_errors: &[],
            challenge_errors: &[],
        }),
        redirect.body
    );

    assert_eq!(
        new::render(&New {
            locale: "en",
            url: "/settings/migration/redirect",
            authenticity_token: None,
            error_messages: ERROR_MESSAGES,
            with_password: false,
            acct: None,
            acct_errors: &[],
            challenge_errors: &[],
        }),
        cases["new_external"].body
    );
}
