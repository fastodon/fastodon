use std::collections::HashMap;

use mastodon::app::views::admin::accounts::user_ip;

#[derive(serde::Deserialize)]
struct Case {
    body: String,
}

fn oracle() -> HashMap<String, Case> {
    serde_json::from_str(include_str!("fixtures/admin_accounts.json")).expect("fixture parses")
}

fn link(ip: &str) -> String {
    mastodon::app::helpers::admin_helpers::filter_helper::table_link_to(
        crate::support::views::assets_without_role(),
        "search",
        "Other users with the same IP",
        &format!(
            "/admin/accounts?ip={}",
            mastodon::vendor::action_view::url_encode(ip)
        ),
        &[],
    )
}

#[test]
fn account_user_ip_rows_match_the_haml_oracle() {
    let cases = oracle();
    assert_eq!(
        user_ip::render(&user_ip::UserIp {
            locale: "en",
            ip: "192.0.2.1",
            first: true,
            size: 2,
            search_link: &link("192.0.2.1"),
        }),
        cases["user_ip_first"].body
    );
    assert_eq!(
        user_ip::render(&user_ip::UserIp {
            locale: "en",
            ip: "2001:db8::1",
            first: false,
            size: 2,
            search_link: &link("2001:db8::1"),
        }),
        cases["user_ip_second"].body
    );
}
