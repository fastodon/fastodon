use crate::app::helpers::application_helper::inline_svg_tag_with;
use crate::config::propshaft::Assets;
use crate::vendor::action_view::{self, AttrValue};
use crate::vendor::inline_svg::Transformations;

/// `BrandingHelper#logo_as_symbol_icon`.
pub fn logo_as_symbol_icon(assets: &Assets) -> String {
    inline_svg_tag_with(
        assets,
        "logo-symbol-icon.svg",
        &Transformations {
            class: Some("logo logo--icon"),
            view_box: Some("0 0 79 79"),
            ..Transformations::default()
        },
    )
}

/// `BrandingHelper#logo_as_symbol_wordmark`.
pub fn logo_as_symbol_wordmark(assets: &Assets) -> String {
    inline_svg_tag_with(
        assets,
        "logo-symbol-wordmark.svg",
        &Transformations {
            title: Some("Mastodon"),
            class: Some("logo logo--wordmark"),
            ..Transformations::default()
        },
    )
}

pub fn render_logo(
    vite: &crate::vendor::vite_ruby::Config,
    manifest: &crate::vendor::vite_ruby::Manifest,
    assets: &crate::app::helpers::routing_helper::AssetConfig,
) -> Result<String, crate::app::helpers::routing_helper::Error> {
    let source = crate::app::helpers::routing_helper::frontend_asset_path(
        "images/logo.svg",
        None,
        vite,
        manifest,
        assets,
    )?;
    Ok(action_view::void(
        "img",
        &[
            ("src".to_owned(), AttrValue::str(source)),
            ("alt".to_owned(), AttrValue::str("Mastodon")),
            ("class".to_owned(), AttrValue::str("logo logo--icon")),
        ],
    ))
}
