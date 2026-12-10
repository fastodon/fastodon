use crate::app::views::views_i18n::{t, t_with};
use crate::vendor::action_view::escape_once_html;

pub const TITLE_KEY: &str = "admin.collections.collection_title";

pub struct Show<'a> {
    pub locale: &'a str,
    pub collection: &'a str,
    pub accounts: &'a str,
    pub empty: bool,
    pub nothing_here: &'a str,
}

pub fn page_title(locale: &str, name: &str) -> String {
    format!(
        "{}\n",
        escape_once_html(&t_with(locale, TITLE_KEY, &[("name", name)]))
    )
}

pub fn heading_actions(locale: &str, public_path: &str) -> String {
    format!(
        "<a class=\"button\" target=\"_blank\" rel=\"noopener\" href=\"{}\">{}</a>\n",
        escape_once_html(public_path),
        escape_once_html(t(locale, "admin.collections.open"))
    )
}

pub fn render(view: &Show<'_>) -> String {
    let body = if view.empty {
        format!("{}\n", view.nothing_here)
    } else {
        format!("{}\n", view.accounts)
    };

    format!(
        "<h3>{}</h3>\n{}\n<hr class=\"spacer\">\n<h3>{}</h3>\n\
         <div class=\"batch-table\">\n<div class=\"batch-table__toolbar\"></div>\n\
         <div class=\"batch-table__body\">\n{body}</div>\n</div>\n",
        escape_once_html(t(view.locale, "admin.collections.contents")),
        view.collection,
        escape_once_html(t(view.locale, "admin.collections.accounts")),
    )
}
