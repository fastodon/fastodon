//! `admin/moderation_suggestions/index`.

use crate::app::views::views_i18n::{t, title};
use crate::vendor::action_view::escape_once_html;

pub struct Index<'a> {
    pub locale: &'a str,
    /// The rendered `_moderation_suggestion_target` partials.
    pub items: &'a [String],
}

pub fn page_title(locale: &str) -> String {
    title(locale, "admin.moderation_suggestions.title")
}

/// `content_for(:heading)`.
pub fn heading(locale: &str, links: &str) -> String {
    format!(
        "<div class=\"content__heading__row\">\n<h1>{}</h1>\n</div>\n{links}\n",
        page_title(locale)
    )
}

pub fn render(view: &Index<'_>) -> String {
    if view.items.is_empty() {
        return format!(
            "<hr class=\"spacer\">\n<div class=\"muted-hint center-text\">\n{}\n</div>\n",
            escape_once_html(t(view.locale, "admin.moderation_suggestions.empty"))
        );
    }
    format!(
        "<hr class=\"spacer\">\n<div class=\"applications-list\">\n{}\n</div>\n",
        view.items.concat()
    )
}
