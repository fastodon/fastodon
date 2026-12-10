use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::views_i18n::t;
use crate::config::propshaft::Assets;
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};

pub fn render(locale: &str, assets: &Assets, profile_edit_path: &str) -> String {
    format!(
        "<aside class=\"callout\">\n{}\n<div class=\"content\">\n<div class=\"body\">\n\
         <p class=\"title\">{}</p>\n<p>{}</p>\n</div>\n{}\n</div>\n</aside>\n",
        material_symbol(assets, "info"),
        escape_once_html(t(locale, "edit_profile.redesign_title")),
        escape_once_html(t(locale, "edit_profile.redesign_body")),
        action_view::link_to(
            Some(&Content::text(t(locale, "edit_profile.redesign_button"))),
            profile_edit_path,
            &[] as &[(String, AttrValue)],
        )
    )
}
