use std::collections::HashMap;

use indexmap::IndexMap;
use mastodon::app::views::errors::self_destruct::{self, SelfDestruct};
use mastodon::app::views::layouts::application::Layout;
use mastodon::app::views::layouts::auth::{self as auth_layout, Auth};

fn oracle() -> HashMap<String, String> {
    serde_json::from_str(include_str!("fixtures/auth_layouts.json")).expect("fixture parses")
}

const FAVICON_SIZES: [u32; 3] = [16, 32, 48];
const APPLE_ICON_SIZES: [u32; 11] = [57, 60, 72, 76, 114, 120, 144, 152, 167, 180, 1024];

const LOGO_WORDMARK: &str = "<svg class=\"logo logo--wordmark\"></svg>";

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

struct Case {
    flashes: &'static str,
    within_authorization_flow: bool,
    user_signed_in: bool,
    controller_name: &'static str,
}

fn page(case: &Case) -> String {
    let body = self_destruct::render(&SelfDestruct {
        locale: "en",
        domain: "example.test",
        user_signed_in: case.user_signed_in,
        controller_name: case.controller_name,
        login_link: "<a href=\"/auth/sign_in\">Log in</a>",
        edit_user_registration_path: "/auth/edit",
        new_user_password_path: "/auth/password/new",
        destroy_user_session_path: "/auth/sign_out",
    });
    let content = auth_layout::content(&Auth {
        root_path: "/",
        logo_wordmark: LOGO_WORDMARK,
        within_authorization_flow: case.within_authorization_flow,
        flashes: case.flashes,
        body: &body,
    });
    let header_tags = auth_layout::header_tags("<script src=\"/packs/public.tsx\"></script>");
    let attributes = html_attributes();
    let favicons = icons(&FAVICON_SIZES, "favicon");
    let apple = icons(&APPLE_ICON_SIZES, "apple-touch-icon");

    auth_layout::render(&Layout {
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
        body_classes: "",
        content: &content,
    })
}

#[test]
fn the_auth_layout_and_self_destruct_page_match_the_haml_oracle() {
    let cases = oracle();
    let base = Case {
        flashes: "",
        within_authorization_flow: false,
        user_signed_in: false,
        controller_name: "home",
    };

    assert_eq!(page(&base), cases["self_destruct"]);
    assert_eq!(
        page(&Case {
            flashes: "<div class=\"flash-message alert\">\n<strong>Nope</strong>\n</div>\n<div class=\"flash-message notice\">\n<strong>Saved</strong>\n</div>\n",
            ..base
        }),
        cases["self_destruct_flashes"]
    );
    assert_eq!(
        page(&Case {
            within_authorization_flow: true,
            ..base
        }),
        cases["self_destruct_authorization_flow"]
    );
    assert_eq!(
        page(&Case {
            user_signed_in: true,
            ..base
        }),
        cases["self_destruct_signed_in"]
    );
    assert_eq!(
        page(&Case {
            controller_name: "sessions",
            ..base
        }),
        cases["self_destruct_sessions"]
    );
    assert_eq!(
        page(&Case {
            controller_name: "passwords",
            ..base
        }),
        cases["self_destruct_passwords"]
    );
}
