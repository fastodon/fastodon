//! `admin/moderation_subscriptions/logs`. The page sets no `page_title`.

use crate::app::views::admin::moderation_subscriptions::pagination_line;
use crate::app::views::views_i18n::t;
use crate::vendor::action_view::escape_once_html;

pub struct Logs<'a> {
    pub locale: &'a str,
    /// The rendered `admin/action_logs/_action_log` partials.
    pub items: &'a [String],
    pub pagination: &'a str,
}

/// `content_for(:heading)`.
pub fn heading(locale: &str, links: &str) -> String {
    format!(
        "<div class=\"content__heading__row\">\n<h1>{}</h1>\n</div>\n{links}\n",
        escape_once_html(t(locale, "admin.moderation_subscriptions_logs.title"))
    )
}

pub fn render(view: &Logs<'_>) -> String {
    let list = if view.items.is_empty() {
        format!(
            "<div class=\"muted-hint center-text\">\n{}\n</div>\n",
            escape_once_html(t(view.locale, "admin.action_logs.empty"))
        )
    } else {
        format!(
            "<div class=\"report-notes\">\n{}\n</div>\n",
            view.items.concat()
        )
    };
    format!(
        "<hr class=\"spacer\">\n{list}{}",
        pagination_line(view.pagination)
    )
}
