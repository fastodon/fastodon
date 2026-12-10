pub mod drafts;
pub mod generates;
pub mod histories;
pub mod index;
pub mod links;
pub mod previews;

use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::views_i18n::{t, title};
use crate::config::propshaft::Assets;
use crate::vendor::action_view::escape_once_html;

pub fn page_title(locale: &str) -> String {
    title(locale, "admin.terms_of_service.title")
}

pub fn heading(locale: &str, links: &str) -> String {
    format!(
        "<h1>{}</h1>\n{links}\n",
        escape_once_html(t(locale, "admin.terms_of_service.title"))
    )
}

pub fn back_link(locale: &str, assets: &Assets, path: &str) -> String {
    format!(
        "<div class=\"back-link\">\n<a href=\"{}\">{}\n{}\n</a></div>\n",
        escape_once_html(path),
        material_symbol(assets, "chevron_left"),
        escape_once_html(t(locale, "admin.terms_of_service.back"))
    )
}
