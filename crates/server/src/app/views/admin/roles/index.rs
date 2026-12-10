use crate::app::views::views_i18n::{t, title};
use crate::vendor::action_view::{self, AttrValue, Content};

pub const TITLE_KEY: &str = "admin.roles.title";

pub struct Index<'a> {
    pub locale: &'a str,
    pub everyone_items: &'a [String],
    pub items: &'a [String],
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
            Some(&Content::text(t(locale, "admin.roles.add_new"))),
            new_path,
            &[("class".to_owned(), AttrValue::str("button"))],
        )
    )
}

pub fn render(view: &Index<'_>) -> String {
    format!(
        "<p>{}</p>\n<hr class=\"spacer\">\n\
         <div class=\"announcements-list\">\n{}\n</div>\n<hr class=\"spacer\">\n\
         <div class=\"announcements-list\">\n{}\n</div>\n",
        t(view.locale, "admin.roles.description_html"),
        view.everyone_items.concat(),
        view.items.concat(),
    )
}
