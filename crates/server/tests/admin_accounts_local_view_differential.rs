use std::collections::HashMap;

use mastodon::app::views::admin::accounts::{local_account, user_ip};

#[derive(serde::Deserialize)]
struct Case {
    body: String,
}

fn oracle() -> HashMap<String, Case> {
    serde_json::from_str(include_str!("fixtures/admin_accounts.json")).expect("fixture parses")
}

fn table_link(icon: &str, label: &str, path: &str, options: &[(&str, &str)]) -> String {
    mastodon::app::helpers::admin_helpers::filter_helper::table_link_to(
        crate::support::views::assets_without_role(),
        icon,
        label,
        path,
        options,
    )
}

fn ip_rows(values: &[&str]) -> String {
    values
        .iter()
        .enumerate()
        .map(|(index, ip)| {
            let encoded_ip = ip.replace(':', "%3A");
            let link = table_link(
                "search",
                "Other users with the same IP",
                &format!("/admin/accounts?ip={encoded_ip}"),
                &[],
            );
            user_ip::render(&user_ip::UserIp {
                locale: "en",
                ip,
                first: index == 0,
                size: values.len(),
                search_link: &link,
            })
        })
        .collect()
}

fn post_options(confirm: bool) -> Vec<(&'static str, &'static str)> {
    if confirm {
        vec![("method", "post"), ("data-confirm", "Are you sure?")]
    } else {
        vec![("method", "post")]
    }
}

#[test]
fn local_account_rows_match_the_haml_oracle() {
    let cases = oracle();
    let avatar = table_link(
        "delete",
        "Remove avatar",
        "/admin/accounts/7/remove_avatar",
        &post_options(true),
    );
    let header = table_link(
        "delete",
        "Remove header",
        "/admin/accounts/7/remove_header",
        &post_options(true),
    );
    let role = table_link("contact_mail", "Change role", "/admin/users/17/role", &[]);
    let email = table_link(
        "edit",
        "Change email",
        "/admin/accounts/7/change_email",
        &[],
    );
    let same_domain = table_link(
        "search",
        "Other users with the same email domain",
        "/admin/accounts?email=%25%40example.com",
        &[],
    );
    let block_domain = table_link(
        "hide_source",
        "Block email domain",
        "/admin/email_domain_blocks/new?_domain=example.com",
        &[],
    );
    let resend = table_link(
        "refresh",
        "Resend confirmation link",
        "/admin/accounts/7/confirmation/resend",
        &post_options(false),
    );
    let disable = table_link(
        "lock_open",
        "Disable 2FA",
        "/admin/users/17/two_factor_authentication",
        &[("method", "delete")],
    );
    let reset = table_link(
        "key",
        "Reset password",
        "/admin/accounts/7/reset",
        &post_options(true),
    );
    let ips = ip_rows(&["192.0.2.1", "2001:db8::1"]);
    assert_eq!(
        local_account::render(&local_account::LocalAccount {
            locale: "en",
            avatar_link: Some(&avatar),
            header_link: Some(&header),
            role_name: "Moderator",
            change_role_link: &role,
            email_rowspan: 3,
            email: "alice@example.com",
            change_email_link: &email,
            same_email_domain_link: &same_domain,
            add_email_domain_block_link: Some(&block_domain),
            unconfirmed_email: Some("alice-new@example.net"),
            confirmed: true,
            resend_confirmation_link: &resend,
            security_rowspan: 2,
            two_factor_enabled: true,
            security_link: Some(&disable),
            reset_password_link: Some(&reset),
            locale_name: "English",
            joined_iso8601: "2023-11-14T22:13:20Z",
            joined_label: "Nov 14, 2023",
            ip_rows: &ips,
            activity: Some(("2023-11-15T10:30:00Z", "Nov 15, 2023")),
            invited_by_link: Some(
                "<a class=\"name-tag\" title=\"inviter\" href=\"/admin/accounts/9\">inviter</a>",
            ),
        }),
        cases["local_account_full"].body
    );

    let role = table_link("contact_mail", "Change role", "/admin/users/18/role", &[]);
    let email = table_link(
        "edit",
        "Change email",
        "/admin/accounts/8/change_email",
        &[],
    );
    let same_domain = table_link(
        "search",
        "Other users with the same email domain",
        "/admin/accounts?email=%25%40example.org",
        &[],
    );
    let block_domain = table_link(
        "hide_source",
        "Block email domain",
        "/admin/email_domain_blocks/new?_domain=example.org",
        &[],
    );
    let resend = table_link(
        "refresh",
        "Resend confirmation link",
        "/admin/accounts/8/confirmation/resend",
        &post_options(false),
    );
    let reset = table_link(
        "key",
        "Reset password",
        "/admin/accounts/8/reset",
        &post_options(true),
    );
    let minimal = |security_link: Option<&str>| {
        local_account::render(&local_account::LocalAccount {
            locale: "en",
            avatar_link: None,
            header_link: None,
            role_name: "No role assigned",
            change_role_link: &role,
            email_rowspan: 3,
            email: "bob@example.org",
            change_email_link: &email,
            same_email_domain_link: &same_domain,
            add_email_domain_block_link: Some(&block_domain),
            unconfirmed_email: None,
            confirmed: false,
            resend_confirmation_link: &resend,
            security_rowspan: 2,
            two_factor_enabled: false,
            security_link,
            reset_password_link: Some(&reset),
            locale_name: "English",
            joined_iso8601: "2023-11-14T22:13:20Z",
            joined_label: "Nov 14, 2023",
            ip_rows: "",
            activity: None,
            invited_by_link: None,
        })
    };
    assert_eq!(minimal(None), cases["local_account_minimal"].body);

    let disable_token = table_link(
        "lock_open",
        "Temporarily disable security code challenge",
        "/admin/users/18/sign_in_token_authentication",
        &[("method", "delete"), ("data-confirm", "Are you sure?")],
    );
    assert_eq!(
        minimal(Some(&disable_token)),
        cases["local_account_sign_in_token"].body
    );

    let enable_token = table_link(
        "lock",
        "Enable security code challenge",
        "/admin/users/18/sign_in_token_authentication",
        &post_options(true),
    );
    assert_eq!(
        minimal(Some(&enable_token)),
        cases["local_account_sign_in_token_disabled"].body
    );
}
