use crate::app::views::views_i18n::{t, title};
use crate::vendor::action_view::escape_once_html;

pub struct Index<'a> {
    pub locale: &'a str,
    pub items: &'a [String],
    pub pagination: &'a str,
}

pub fn page_title(locale: &str) -> String {
    title(locale, "login_activities.title")
}

pub fn render(view: &Index<'_>) -> String {
    let list = if view.items.is_empty() {
        format!(
            "<div class=\"muted-hint center-text\">\n{}\n</div>\n",
            escape_once_html(t(view.locale, "login_activities.empty"))
        )
    } else {
        format!(
            "<div class=\"announcements-list\">\n{}\n</div>\n",
            view.items.concat()
        )
    };

    format!(
        "<p>{}</p>\n<hr class=\"spacer\">\n{list}{}\n",
        t(view.locale, "login_activities.description_html"),
        view.pagination
    )
}
