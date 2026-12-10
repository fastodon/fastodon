use std::collections::HashMap;

use mastodon::app::views::settings::relay_preferences::show::{self, RelayRow, Show};

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    page_title: String,
    heading: String,
}

fn oracle() -> HashMap<String, Page> {
    serde_json::from_str(include_str!("fixtures/settings_relay_preferences.json"))
        .expect("fixture parses")
}

/// The oracle stubs `account_bio_format` with a marker around the escaped bio; the real formatter
/// has its own differential tests.
fn bio(note: &str) -> String {
    format!(
        "<bio>{}</bio>",
        mastodon::vendor::action_view::escape_once_html(note)
    )
}

fn render(enabled: &[i64]) -> String {
    let bios = [bio("A relay for <b>everyone</b>"), bio(""), bio("Third")];
    let rows = [(4, "Relay & friends"), (9, ""), (12, "Third <relay>")];
    let relays: Vec<RelayRow<'_>> = rows
        .iter()
        .zip(&bios)
        .map(|((id, name), bio)| RelayRow {
            id: *id,
            display_name: name,
            bio_html: bio,
            enabled: enabled.contains(id),
        })
        .collect();
    show::render(&Show {
        locale: "en",
        url: "/settings/relay_preferences",
        authenticity_token: None,
        site_hostname: "cb6e6126.ngrok.io",
        relays: &relays,
    })
}

#[test]
fn the_relay_preferences_page_matches_the_haml_oracle() {
    let cases = oracle();

    let empty = &cases["empty"];
    assert_eq!(show::page_title("en"), empty.page_title);
    assert_eq!(show::heading("en"), empty.heading);
    assert_eq!(
        show::render(&Show {
            locale: "en",
            url: "/settings/relay_preferences",
            authenticity_token: None,
            site_hostname: "cb6e6126.ngrok.io",
            relays: &[],
        }),
        empty.body
    );

    assert_eq!(render(&[]), cases["none_enabled"].body);
    assert_eq!(render(&[9, 12]), cases["some_enabled"].body);
}
