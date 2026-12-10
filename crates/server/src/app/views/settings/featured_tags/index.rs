use crate::app::views::views_i18n::{t, title};
use crate::vendor::action_view::escape_once_html;

pub fn page_title(locale: &str) -> String {
    title(locale, "settings.featured_tags")
}

pub fn heading(locale: &str, navigation: &str) -> String {
    format!(
        "<h1>{}</h1>\n{navigation}\n",
        escape_once_html(t(locale, "settings.profile"))
    )
}

pub fn render(notice: &str) -> String {
    format!("{notice}\n")
}
