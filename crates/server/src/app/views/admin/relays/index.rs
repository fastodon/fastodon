use crate::app::views::views_i18n::{t, title};
use crate::vendor::action_view::{self, AttrValue, Content};

pub struct Index<'a> {
    pub locale: &'a str,
    pub items: &'a [String],
}

pub fn page_title(locale: &str) -> String {
    title(locale, "admin.relays.title")
}

/// `content_for :heading_actions`: set up the first relay, or add another.
pub fn heading_actions(locale: &str, empty: bool, new_relay_path: &str) -> String {
    let label = if empty {
        t(locale, "admin.relays.setup")
    } else {
        t(locale, "admin.relays.add_new")
    };
    format!(
        "{}\n",
        action_view::link_to(
            Some(&Content::text(label)),
            new_relay_path,
            &[("class".to_owned(), AttrValue::str("button button--block"))],
        )
    )
}

pub fn render(view: &Index<'_>) -> String {
    let lead = format!(
        "<p>{}</p>\n",
        t(view.locale, "admin.relays.description_html")
    );
    if view.items.is_empty() {
        return lead;
    }
    format!(
        "{lead}<hr class=\"spacer\">\n<div class=\"applications-list\">\n{}\n</div>\n",
        view.items.concat()
    )
}
