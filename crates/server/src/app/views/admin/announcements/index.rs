use crate::app::views::views_i18n::{t, title};
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};

pub struct Index<'a> {
    pub locale: &'a str,
    pub all_link: &'a str,
    pub live_link: &'a str,
    pub items: &'a [String],
    pub pagination: &'a str,
}

pub fn page_title(locale: &str) -> String {
    title(locale, "admin.announcements.title")
}

pub fn heading_actions(locale: &str, new_announcement_path: &str) -> String {
    format!(
        "{}\n",
        action_view::link_to(
            Some(&Content::text(t(locale, "admin.announcements.new.title"))),
            new_announcement_path,
            &[("class".to_owned(), AttrValue::str("button"))],
        )
    )
}

pub fn live_label(locale: &str, count: &str) -> String {
    format!(
        "{} ({count})",
        escape_once_html(t(locale, "admin.announcements.live"))
    )
}

pub fn render(view: &Index<'_>) -> String {
    let list = if view.items.is_empty() {
        format!(
            "<div class=\"muted-hint center-text\">\n{}\n</div>\n",
            escape_once_html(t(view.locale, "admin.announcements.empty"))
        )
    } else {
        format!(
            "<div class=\"announcements-list\">\n{}\n</div>\n",
            view.items.concat()
        )
    };

    format!(
        "<div class=\"filters\">\n<div class=\"filter-subset\">\n<strong>{}</strong>\n<ul>\n\
         <li>{}</li>\n<li>{}</li>\n</ul>\n</div>\n</div>\n{list}{}\n",
        escape_once_html(t(view.locale, "admin.relays.status")),
        view.all_link,
        view.live_link,
        view.pagination
    )
}
