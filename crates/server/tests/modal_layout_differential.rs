use std::collections::HashMap;

use indexmap::IndexMap;
use mastodon::app::views::auth::challenges::new::{self, New};
use mastodon::app::views::auth::shared::links::{self, Links};
use mastodon::app::views::layouts::application::Layout;
use mastodon::app::views::layouts::modal::{self as modal_layout, AccountHeader, Modal};

fn oracle() -> HashMap<String, String> {
    serde_json::from_str(include_str!("fixtures/modal_layout.json")).expect("fixture parses")
}

const FAVICON_SIZES: [u32; 3] = [16, 32, 48];
const APPLE_ICON_SIZES: [u32; 11] = [57, 60, 72, 76, 114, 120, 144, 152, 167, 180, 1024];

fn html_attributes() -> IndexMap<&'static str, String> {
    let mut attributes = IndexMap::new();
    attributes.insert("lang", "en".to_owned());
    attributes.insert("class", "no-reduce-motion".to_owned());
    attributes.insert("data-contrast", "auto".to_owned());
    attributes.insert("data-color-scheme", "auto".to_owned());
    attributes.insert("data-system-theme", "true".to_owned());
    attributes
}

fn icons(sizes: &[u32], stem: &str) -> Vec<(u32, String)> {
    sizes
        .iter()
        .map(|size| (*size, format!("/packs/icons/{stem}-{size}x{size}.png")))
        .collect()
}

fn page(signed_in: bool, header: bool) -> String {
    let footer = links::render(&Links {
        locale: "en",
        user_signed_in: signed_in,
        confirmed: true,
        unconfirmed_email: false,
        controller_name: "home",
        login_link: "<a href=\"/auth/sign_in\">Log in</a>",
        edit_user_registration_path: "/auth/edit",
        available_sign_up_url: "/auth/sign_up",
        new_user_password_path: "/auth/password/new",
        new_user_confirmation_path: "/auth/confirmation/new",
        destroy_user_session_path: "/auth/sign_out?continue=true",
    });
    let body = new::render(&New {
        locale: "en",
        request_method: "get",
        auth_challenge_path: "/auth/challenge",
        authenticity_token: None,
        return_to: None,
        current_password_errors: &[],
        links: &footer,
    });
    let account = AccountHeader {
        avatar_url: "/system/avatar.png",
        local_username_and_domain: "alice@example.test",
        destroy_user_session_path: "/auth/sign_out?continue=true",
    };
    let content = modal_layout::content(&Modal {
        locale: "en",
        assets: crate::support::views::assets_without_role(),
        account_header: (signed_in && header).then_some(&account),
        mascot_url: "/packs/elephant.svg",
        body: &body,
    });
    let header_tags = modal_layout::header_tags("<script src=\"/packs/public.tsx\"></script>");
    let attributes = html_attributes();
    let favicons = icons(&FAVICON_SIZES, "favicon");
    let apple = icons(&APPLE_ICON_SIZES, "apple-touch-icon");

    modal_layout::render(&Layout {
        html_attributes: &attributes,
        cdn_host: None,
        storage_host: None,
        favicons: &favicons,
        apple_icons: &apple,
        mask_icon: Some("/packs/images/logo-symbol-icon.svg"),
        manifest_path: "/manifest",
        javascript_inline_tag: "<script type=\"text/javascript\">INLINE</script>",
        theme_color_tags:
            "<meta name=\"theme-color\" content=\"#181820\" media=\"(prefers-color-scheme: dark)\">",
        html_title: "Page - Mastodon",
        theme_style_tags: "<link rel=\"stylesheet\" href=\"/packs/theme.css\" />",
        vite_polyfills_tag: Some("<script src=\"/packs/polyfills.js\"></script>"),
        vite_inert_stylesheet: "<link rel=\"stylesheet\" id=\"inert-style\" />",
        vite_common_tag: "<script src=\"/packs/common.ts\"></script>",
        vite_preload_locale: "<link rel=\"modulepreload\" href=\"/packs/en.json\">",
        csrf_meta_tags: Some(
            "<meta name=\"csrf-param\" content=\"authenticity_token\" /><meta name=\"csrf-token\" content=\"TOKEN\" />",
        ),
        csp_nonce: "NONCE123",
        custom_stylesheet: None,
        header_tags: Some(&header_tags),
        body_classes: modal_layout::BODY_CLASSES,
        content: &content,
    })
}

#[test]
fn the_modal_layout_matches_the_haml_oracle() {
    let cases = oracle();
    assert_eq!(page(false, true), cases["anonymous"]);
    assert_eq!(page(true, true), cases["signed_in"]);
    assert_eq!(page(true, false), cases["hidden_header"]);
}
