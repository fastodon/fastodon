//! `admin/moderation_subscriptions/index`.

use crate::app::views::views_i18n::{t, title};
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};

pub struct Index<'a> {
    pub locale: &'a str,
    /// The rendered `_moderation_subscription` partials.
    pub items: &'a [String],
}

pub fn page_title(locale: &str) -> String {
    title(locale, "admin.moderation_subscriptions.title")
}

/// `content_for(:heading)`: the title, the add button when `can?(:create,
/// :moderation_subscription)`, and the tabs.
pub fn heading(locale: &str, new_path: Option<&str>, links: &str) -> String {
    let add = new_path
        .map(|path| {
            action_view::link_to(
                Some(&Content::text(t(
                    locale,
                    "admin.moderation_subscriptions.add_new",
                ))),
                path,
                &[
                    ("class".to_owned(), AttrValue::str("button")),
                    ("id".to_owned(), AttrValue::str("add-subscription-button")),
                ],
            )
        })
        .unwrap_or_default();
    format!(
        "<div class=\"content__heading__row\">\n<h1>{}</h1>\n\
         <div class=\"content__heading__actions\">\n{add}\n</div>\n</div>\n{links}\n",
        page_title(locale)
    )
}

pub fn render(view: &Index<'_>) -> String {
    if view.items.is_empty() {
        return format!(
            "<hr class=\"spacer\">\n<div class=\"muted-hint center-text\">\n{}\n</div>\n",
            escape_once_html(t(view.locale, "admin.moderation_subscriptions.empty"))
        );
    }
    format!(
        "<hr class=\"spacer\">\n<div class=\"applications-list\">\n{}\n</div>\n",
        view.items.concat()
    )
}
