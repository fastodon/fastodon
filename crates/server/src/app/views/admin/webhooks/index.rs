use crate::app::views::views_i18n::{t, title};
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};

pub const TITLE_KEY: &str = "admin.webhooks.title";

pub struct Index<'a> {
    pub locale: &'a str,
    pub items: &'a [String],
    pub pagination: &'a str,
}

pub fn page_title(locale: &str) -> String {
    title(locale, TITLE_KEY)
}

pub fn heading_actions(locale: &str, can_create: bool, new_path: &str) -> String {
    if !can_create {
        return String::new();
    }
    format!(
        "{}\n",
        action_view::link_to(
            Some(&Content::text(t(locale, "admin.webhooks.add_new"))),
            new_path,
            &[("class".to_owned(), AttrValue::str("button"))],
        )
    )
}

pub fn render(view: &Index<'_>) -> String {
    let body = if view.items.is_empty() {
        format!(
            "<div class=\"muted-hint center-text\">\n{}\n</div>\n",
            escape_once_html(t(view.locale, "admin.webhooks.empty"))
        )
    } else {
        format!(
            "<div class=\"applications-list\">\n{}\n</div>\n{}\n",
            view.items.concat(),
            view.pagination
        )
    };

    format!(
        "<p>{}</p>\n<hr class=\"spacer\">\n{body}",
        t(view.locale, "admin.webhooks.description_html")
    )
}
