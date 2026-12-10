use crate::app::views::views_i18n::{t, title};
use crate::vendor::action_view::escape_once_html;

pub struct Index<'a> {
    pub locale: &'a str,
    pub filter_links: &'a [String],
    pub items: &'a [String],
    pub pagination: &'a str,
}

pub fn page_title(locale: &str) -> String {
    title(locale, "admin.disputes.appeals.title")
}

pub fn pending_label(locale: &str, count: &str) -> String {
    format!(
        "{} ({count})",
        escape_once_html(t(locale, "admin.accounts.moderation.pending"))
    )
}

pub fn render(view: &Index<'_>) -> String {
    let filters: String = view
        .filter_links
        .iter()
        .map(|link| format!("<li>{link}</li>\n"))
        .collect();

    let list = if view.items.is_empty() {
        format!(
            "<div class=\"muted-hint center-text\">\n{}\n</div>\n",
            escape_once_html(t(view.locale, "admin.disputes.appeals.empty"))
        )
    } else {
        format!(
            "<div class=\"announcements-list\">\n{}\n</div>\n",
            view.items.concat()
        )
    };

    format!(
        "<div class=\"filters\">\n<div class=\"filter-subset\">\n<strong>{}</strong>\n<ul>\n\
         {filters}</ul>\n</div>\n</div>\n{list}{}\n",
        escape_once_html(t(view.locale, "admin.tags.review")),
        view.pagination
    )
}
