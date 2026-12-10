use std::collections::HashMap;

use indexmap::IndexMap;
use mastodon::app::views::layouts::application::{self, Layout};

fn oracle() -> HashMap<String, String> {
    serde_json::from_str(include_str!("fixtures/layouts.json")).expect("fixture parses")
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

fn icons(sizes: &[u32], site: bool, frontend: &str) -> Vec<(u32, String)> {
    sizes
        .iter()
        .map(|size| {
            let href = if site {
                format!("/system/{frontend}-{size}.png")
            } else {
                format!("/packs/icons/{frontend}-{size}x{size}.png")
            };
            (*size, href)
        })
        .collect()
}

fn base<'a>(
    attributes: &'a IndexMap<&'static str, String>,
    favicons: &'a [(u32, String)],
    apple: &'a [(u32, String)],
) -> Layout<'a> {
    Layout {
        html_attributes: attributes,
        cdn_host: None,
        storage_host: None,
        favicons,
        apple_icons: apple,
        mask_icon: Some("/packs/images/logo-symbol-icon.svg"),
        manifest_path: "/manifest",
        javascript_inline_tag: "<script type=\"text/javascript\">INLINE</script>",
        theme_color_tags:
            "<meta name=\"theme-color\" content=\"#181820\" media=\"(prefers-color-scheme: dark)\">",
        html_title: "Page - Mastodon",
        theme_style_tags: "<link rel=\"stylesheet\" href=\"/packs/theme.css\" />",
        vite_polyfills_tag: Some("<script src=\"/packs/polyfills.js\"></script>"),
        vite_inert_stylesheet: "<link rel=\"stylesheet\" id=\"inert-style\" />",
        vite_common_tag: "<script src=\"/packs/common.js\"></script>",
        vite_preload_locale: "<link rel=\"modulepreload\" href=\"/packs/en.json\">",
        csrf_meta_tags: Some(
            "<meta name=\"csrf-param\" content=\"authenticity_token\" /><meta name=\"csrf-token\" content=\"TOKEN\" />",
        ),
        csp_nonce: "NONCE123",
        custom_stylesheet: None,
        header_tags: None,
        body_classes: "admin",
        content: "<p>BODY</p>",
    }
}

#[test]
fn the_application_layout_matches_the_haml_oracle() {
    let cases = oracle();
    let attributes = html_attributes();
    let favicons = icons(&FAVICON_SIZES, false, "favicon");
    let apple = icons(&APPLE_ICON_SIZES, false, "apple-touch-icon");

    let minimal = base(&attributes, &favicons, &apple);
    assert_eq!(application::render(&minimal), cases["application_minimal"]);

    let site_favicons = icons(&FAVICON_SIZES, true, "favicon");
    let site_apple = icons(&APPLE_ICON_SIZES, true, "app-icon");
    let full = Layout {
        cdn_host: Some("https://cdn.example"),
        storage_host: Some("https://files.example"),
        favicons: &site_favicons,
        apple_icons: &site_apple,
        custom_stylesheet: Some("<link rel=\"stylesheet\" href=\"/custom.css\" media=\"all\" />"),
        header_tags: Some("<meta name=\"extra\">"),
        content: "<main>ADMIN</main>",
        ..base(&attributes, &favicons, &apple)
    };
    assert_eq!(application::render(&full), cases["application_full"]);

    let no_mask = Layout {
        mask_icon: None,
        csrf_meta_tags: None,
        content: "",
        ..base(&attributes, &favicons, &apple)
    };
    assert_eq!(
        application::render(&no_mask),
        cases["application_no_mask_icon"]
    );
}
