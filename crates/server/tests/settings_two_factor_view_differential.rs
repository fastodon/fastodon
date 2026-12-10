use std::collections::HashMap;

use mastodon::app::helpers::admin_helpers::filter_helper::table_link_to;
use mastodon::app::views::settings::two_factor_authentication::otp_authentication::show as otp;
use mastodon::app::views::settings::two_factor_authentication::recovery_codes::index as recovery;
use mastodon::app::views::settings::two_factor_authentication_methods::index as methods;
use mastodon::app::views::views_i18n::t;

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    page_title: String,
    heading_actions: String,
}

fn oracle() -> HashMap<String, Page> {
    serde_json::from_str(include_str!("fixtures/settings_two_factor.json")).expect("fixture parses")
}

const DOMAIN: &str = "cb6e6126.ngrok.io";
const DISABLE_PATH: &str = "/settings/two_factor_authentication_methods/disable";
const OTP_PATH: &str = "/settings/otp_authentication";

fn link(icon: &str, key: &str, path: &str, options: &[(&str, &str)]) -> String {
    table_link_to(
        crate::support::views::assets_without_role(),
        icon,
        t("en", key),
        path,
        options,
    )
}

/// The page as `two_factor_authentication_methods_controller::render_index` fills it.
fn methods_page(
    otp: bool,
    webauthn: bool,
    recovery_codes: bool,
    require_2fa: bool,
) -> (String, String) {
    let otp_links = if otp {
        vec![
            link(
                "edit",
                "two_factor_authentication.edit",
                OTP_PATH,
                &[("method", "get")],
            ),
            link(
                "delete",
                "otp_authentication.delete",
                OTP_PATH,
                &[
                    ("method", "delete"),
                    (
                        "data-confirm",
                        t("en", "otp_authentication.delete_confirmation"),
                    ),
                ],
            ),
        ]
    } else {
        vec![link(
            "add",
            "two_factor_authentication.add",
            OTP_PATH,
            &[("method", "get")],
        )]
    };
    let webauthn_link = if webauthn {
        link(
            "edit",
            "two_factor_authentication.edit",
            "/settings/security_keys",
            &[("method", "get")],
        )
    } else {
        link(
            "key",
            "two_factor_authentication.add",
            "/settings/security_keys/new",
            &[("method", "get")],
        )
    };
    let enabled = otp || webauthn;
    let body = methods::render(&methods::Index {
        locale: "en",
        two_factor_enabled: enabled,
        require_2fa,
        domain: DOMAIN,
        assets: crate::support::views::assets_without_role(),
        otp_links: &otp_links,
        webauthn_link: &webauthn_link,
        has_recovery_codes: recovery_codes,
        recovery_codes_path: "/settings/two_factor_authentication/recovery_codes",
    });
    let actions =
        methods::heading_actions("en", enabled, require_2fa, DISABLE_PATH).unwrap_or_default();
    (body, actions)
}

#[test]
fn the_settings_two_factor_pages_match_the_haml_oracle() {
    let cases = oracle();

    for (name, otp, webauthn, recovery_codes, require_2fa) in [
        ("methods_disabled", false, false, false, false),
        ("methods_otp", true, false, true, false),
        ("methods_webauthn", false, true, true, false),
        ("methods_both", true, true, false, false),
        ("methods_required", true, false, true, true),
    ] {
        let page = &cases[name];
        assert_eq!(methods::page_title("en"), page.page_title, "{name}");
        let (body, actions) = methods_page(otp, webauthn, recovery_codes, require_2fa);
        assert_eq!(body, page.body, "{name}");
        assert_eq!(actions, page.heading_actions, "{name}");
    }

    for (name, require_2fa, setup_path) in [
        ("otp", false, OTP_PATH),
        ("otp_oauth", false, "/settings/otp_authentication?oauth=1"),
        ("otp_required", true, OTP_PATH),
    ] {
        let page = &cases[name];
        assert_eq!(otp::page_title("en"), page.page_title, "{name}");
        assert_eq!(
            otp::render(&otp::Show {
                locale: "en",
                require_2fa,
                domain: DOMAIN,
                setup_path,
            }),
            page.body,
            "{name}"
        );
    }

    let codes: Vec<String> = ["abc123", "def456", "ghi789"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    let recovery_page = &cases["recovery"];
    assert_eq!(recovery::page_title("en"), recovery_page.page_title);
    assert_eq!(
        recovery::render(&recovery::Index {
            locale: "en",
            codes: &codes,
            return_to_app_url: None,
        }),
        recovery_page.body
    );
    assert_eq!(
        recovery::render(&recovery::Index {
            locale: "en",
            codes: &codes,
            return_to_app_url: Some("https://app.example/callback"),
        }),
        cases["recovery_oauth"].body
    );
}
