use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::views_i18n::{t, t_with};
use crate::config::propshaft::Assets;
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};

pub const TITLE_KEY: &str = "admin.relationships.title";

pub struct Index<'a> {
    pub locale: &'a str,
    pub batch_path: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub relationship_links: &'a [String],
    pub location_links: &'a [String],
    pub back_path: &'a str,
    pub assets: &'a Assets,
    pub items: &'a [String],
    pub nothing_here: &'a str,
    pub pagination: &'a str,
}

pub fn page_title(locale: &str, acct: &str) -> String {
    format!(
        "{}\n",
        escape_once_html(&t_with(locale, TITLE_KEY, &[("acct", acct)]))
    )
}

fn subset(label: &str, links: &[String]) -> String {
    let items: String = links
        .iter()
        .map(|link| format!("<li>{link}</li>\n"))
        .collect();
    format!(
        "<div class=\"filter-subset\">\n<strong>{}</strong>\n<ul>\n{items}</ul>\n</div>\n",
        escape_once_html(label)
    )
}

pub fn render(view: &Index<'_>) -> String {
    let back = action_view::link_to(
        Some(&Content::safe(format!(
            "{}\n{}\n",
            material_symbol(view.assets, "chevron_left"),
            escape_once_html(t(view.locale, "admin.statuses.back_to_account"))
        ))),
        view.back_path,
        &[],
    );

    let token = match view.authenticity_token {
        Some(token) => action_view::self_closing(
            "input",
            &[
                ("type".to_owned(), AttrValue::str("hidden")),
                ("name".to_owned(), AttrValue::str("authenticity_token")),
                ("value".to_owned(), AttrValue::str(token)),
            ],
        ),
        None => String::new(),
    };

    let suspend = action_view::tag(
        "button",
        Some(&Content::safe(format!(
            "{}{}",
            material_symbol(view.assets, "lock"),
            escape_once_html(t(view.locale, "admin.accounts.perform_full_suspension"))
        ))),
        &[
            ("name".to_owned(), AttrValue::str("suspend")),
            ("type".to_owned(), AttrValue::str("submit")),
            ("class".to_owned(), AttrValue::str("table-action-link")),
            (
                "data-confirm".to_owned(),
                AttrValue::str(t(view.locale, "admin.reports.are_you_sure")),
            ),
        ],
    );

    let body = if view.items.is_empty() {
        format!("{}\n", view.nothing_here)
    } else {
        format!("{}\n", view.items.concat())
    };

    format!(
        "<div class=\"filters\">\n{}{}<div class=\"back-link\">\n{back}</div>\n</div>\n\
         <hr class=\"spacer\">\n\
         <form action=\"{}\" accept-charset=\"UTF-8\" method=\"post\">{token}\
         <div class=\"batch-table\">\n<div class=\"batch-table__toolbar\">\n\
         <label class=\"batch-table__toolbar__select batch-checkbox-all\">\n\
         <input type=\"checkbox\" name=\"batch_checkbox_all\" id=\"batch_checkbox_all\" />\n\
         </label>\n<div class=\"batch-table__toolbar__actions\">\n{suspend}\n</div>\n</div>\n\
         <div class=\"batch-table__body\">\n{body}</div>\n</div>\n</form>{}\n",
        subset(
            t(view.locale, "relationships.relationship"),
            view.relationship_links
        ),
        subset(
            t(view.locale, "admin.accounts.location.title"),
            view.location_links
        ),
        escape_once_html(view.batch_path),
        view.pagination,
    )
}
