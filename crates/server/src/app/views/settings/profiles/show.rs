use crate::app::views::views_i18n::title;

pub fn page_title(locale: &str) -> String {
    title(locale, "settings.edit_profile")
}

pub fn heading(locale: &str, navigation: &str) -> String {
    crate::app::views::settings::featured_tags::index::heading(locale, navigation)
}

pub fn render(notice: &str) -> String {
    format!("{notice}\n")
}
