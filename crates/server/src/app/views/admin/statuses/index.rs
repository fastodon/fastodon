use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::admin::statuses::FILTER_KEYS;
use crate::app::views::views_i18n::{t, t_with};
use crate::config::propshaft::Assets;
use crate::vendor::action_view::{self, escape_once_html, AttrValue};

pub const TITLE_KEY: &str = "admin.statuses.title";

pub struct Index<'a> {
    pub locale: &'a str,
    pub all_link: &'a str,
    pub media_link: &'a str,
    pub back_path: &'a str,
    pub report_id: Option<&'a str>,
    pub batch_path: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub page: &'a str,
    pub carried: &'a [(String, String)],
    pub assets: &'a Assets,
    pub rows: &'a str,
    pub empty: bool,
    pub nothing_here: &'a str,
    pub pagination: &'a str,
}

pub fn page_title(locale: &str, name: &str) -> String {
    format!(
        "{}\n",
        escape_once_html(&t_with(locale, TITLE_KEY, &[("name", name)]))
    )
}

pub fn token_field(authenticity_token: Option<&str>) -> String {
    authenticity_token
        .map(|token| {
            action_view::self_closing(
                "input",
                &[
                    ("type".to_owned(), AttrValue::str("hidden")),
                    ("name".to_owned(), AttrValue::str("authenticity_token")),
                    ("value".to_owned(), AttrValue::str(token)),
                ],
            )
        })
        .unwrap_or_default()
}

pub fn back_link(locale: &str, assets: &Assets, path: &str, report_id: Option<&str>) -> String {
    let key = if report_id.is_some() {
        "admin.statuses.back_to_report"
    } else {
        "admin.statuses.back_to_account"
    };
    format!(
        "<div class=\"back-link\">\n<a href=\"{}\">{}\n{}\n</a></div>\n",
        escape_once_html(path),
        material_symbol(assets, "chevron_left"),
        escape_once_html(t(locale, key))
    )
}

pub fn toolbar_button(locale: &str, assets: &Assets, report_id: Option<&str>) -> String {
    let label = match report_id {
        Some(id) => t_with(locale, "admin.statuses.batch.add_to_report", &[("id", id)]),
        None => t(locale, "admin.statuses.batch.report").to_owned(),
    };
    format!(
        "<button name=\"report\" type=\"submit\" class=\"table-action-link\" data-confirm=\"{}\">{}{}</button>\n",
        escape_once_html(t(locale, "admin.reports.are_you_sure")),
        material_symbol(assets, if report_id.is_some() { "add" } else { "flag" }),
        escape_once_html(&label)
    )
}

pub fn render(view: &Index<'_>) -> String {
    let actions = if view.empty {
        String::new()
    } else {
        toolbar_button(view.locale, view.assets, view.report_id)
    };

    let body = if view.empty {
        format!("{}\n", view.nothing_here)
    } else {
        format!("{}\n", view.rows)
    };

    format!(
        "<div class=\"filters\">\n<div class=\"filter-subset\">\n<strong>{}</strong>\n\
         <ul>\n<li>{}</li>\n<li>{}</li>\n</ul>\n</div>\n{}</div>\n<hr class=\"spacer\">\n\
         <form action=\"{}\" accept-charset=\"UTF-8\" method=\"post\">{}{}\n{}\
         <div class=\"batch-table\">\n<div class=\"batch-table__toolbar\">\n\
         <label class=\"batch-table__toolbar__select batch-checkbox-all\">\n\
         <input type=\"checkbox\" name=\"batch_checkbox_all\" id=\"batch_checkbox_all\" />\n</label>\n\
         <div class=\"batch-table__toolbar__actions\">\n{actions}</div>\n</div>\n\
         <div class=\"batch-table__body\">\n{body}</div>\n</div>\n</form>{}\n",
        escape_once_html(t(view.locale, "admin.statuses.media.title")),
        view.all_link,
        view.media_link,
        back_link(
            view.locale,
            view.assets,
            view.back_path,
            view.report_id
        ),
        escape_once_html(view.batch_path),
        token_field(view.authenticity_token),
        action_view::hidden_field_tag("page", Some(view.page)),
        crate::app::views::admin::trends::carried_hidden(&FILTER_KEYS, view.carried),
        view.pagination,
    )
}
