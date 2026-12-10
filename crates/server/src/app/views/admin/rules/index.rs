use crate::app::views::views_i18n::{t, title};
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};

pub struct Index<'a> {
    pub locale: &'a str,
    pub items: &'a [String],
}

pub fn page_title(locale: &str) -> String {
    title(locale, "admin.rules.title")
}

pub fn heading_actions(locale: &str, can_create: bool, new_rule_path: &str) -> String {
    if !can_create {
        return String::new();
    }
    format!(
        "{}\n",
        action_view::link_to(
            Some(&Content::text(t(locale, "admin.rules.add_new"))),
            new_rule_path,
            &[("class".to_owned(), AttrValue::str("button"))],
        )
    )
}

pub fn render(view: &Index<'_>) -> String {
    let list = if view.items.is_empty() {
        format!(
            "<div class=\"muted-hint center-text\">\n{}\n</div>\n",
            escape_once_html(t(view.locale, "admin.rules.empty"))
        )
    } else {
        format!(
            "<div class=\"announcements-list announcements-list--rules\">\n{}\n</div>\n",
            view.items.concat()
        )
    };

    format!("<hr class=\"spacer\">\n{list}")
}
