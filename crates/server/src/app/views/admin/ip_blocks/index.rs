use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::views_i18n::{t, title};
use crate::config::propshaft::Assets;
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};

pub struct Index<'a> {
    pub locale: &'a str,
    pub index_path: &'a str,
    pub batch_path: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub page: &'a str,
    pub ip: Option<&'a str>,
    pub can_destroy: bool,
    pub assets: &'a Assets,
    pub items: &'a [String],
    pub nothing_here: &'a str,
    pub pagination: &'a str,
}

pub fn page_title(locale: &str) -> String {
    title(locale, "admin.ip_blocks.title")
}

pub fn heading_actions(locale: &str, can_create: bool, new_ip_block_path: &str) -> String {
    if !can_create {
        return String::new();
    }
    format!(
        "{}\n",
        action_view::link_to(
            Some(&Content::text(t(locale, "admin.ip_blocks.add_new"))),
            new_ip_block_path,
            &[("class".to_owned(), AttrValue::str("button"))],
        )
    )
}

pub fn batch_button(locale: &str, assets: &Assets, icon: &str, label: &str, name: &str) -> String {
    let body = format!(
        "{}{}",
        material_symbol(assets, icon),
        escape_once_html(label)
    );
    action_view::tag(
        "button",
        Some(&Content::safe(body)),
        &[
            ("name".to_owned(), AttrValue::str(name)),
            ("type".to_owned(), AttrValue::str("submit")),
            ("class".to_owned(), AttrValue::str("table-action-link")),
            (
                "data-confirm".to_owned(),
                AttrValue::str(t(locale, "admin.reports.are_you_sure")),
            ),
        ],
    )
}

pub fn render(view: &Index<'_>) -> String {
    let hidden = action_view::self_closing(
        "input",
        &[
            ("type".to_owned(), AttrValue::str("hidden")),
            ("name".to_owned(), AttrValue::str("page")),
            ("id".to_owned(), AttrValue::str("page")),
            ("value".to_owned(), AttrValue::str(view.page)),
        ],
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
    let mut ip_attributes = Vec::new();
    if let Some(ip) = view.ip {
        ip_attributes.push(("value".to_owned(), AttrValue::str(ip)));
    }
    ip_attributes.extend([
        ("class".to_owned(), AttrValue::str("string optional")),
        ("placeholder".to_owned(), AttrValue::str("192.0.2.0/24")),
        ("type".to_owned(), AttrValue::str("text")),
        ("name".to_owned(), AttrValue::str("ip")),
        ("id".to_owned(), AttrValue::str("ip")),
    ]);
    let search = format!(
        "<form class=\"simple_form\" action=\"{}\" accept-charset=\"UTF-8\" method=\"get\">\
         <div class=\"fields-group\">\n<div class=\"input string optional\">\n{}\n</div>\n</div>\n\
         <div class=\"actions\">\n<button class=\"button\">{}</button>\n\
         <a class=\"button button--dangerous\" href=\"{}\">{}</a>\n</div>\n</form><hr class=\"spacer\">\n",
        escape_once_html(view.index_path),
        action_view::self_closing("input", &ip_attributes),
        escape_once_html(t(view.locale, "admin.ip_blocks.search")),
        escape_once_html(view.index_path),
        escape_once_html(t(view.locale, "admin.ip_blocks.reset")),
    );
    let ip_hidden = view.ip.map_or_else(String::new, |ip| {
        format!(
            "{}\n",
            action_view::self_closing(
                "input",
                &[
                    ("type".to_owned(), AttrValue::str("hidden")),
                    ("name".to_owned(), AttrValue::str("ip")),
                    ("id".to_owned(), AttrValue::str("ip")),
                    ("value".to_owned(), AttrValue::str(ip)),
                ],
            )
        )
    });

    let actions = if view.can_destroy {
        format!(
            "{}\n",
            batch_button(
                view.locale,
                view.assets,
                "close",
                t(view.locale, "admin.ip_blocks.delete"),
                "delete"
            )
        )
    } else {
        String::new()
    };

    let body = if view.items.is_empty() {
        format!("{}\n", view.nothing_here)
    } else {
        format!("{}\n", view.items.concat())
    };

    format!(
        "{search}<form action=\"{}\" accept-charset=\"UTF-8\" method=\"post\">\
         {token}{hidden}\n{ip_hidden}\n<div class=\"batch-table\">\n<div class=\"batch-table__toolbar\">\n\
         <label class=\"batch-table__toolbar__select batch-checkbox-all\">\n\
         <input type=\"checkbox\" name=\"batch_checkbox_all\" id=\"batch_checkbox_all\" />\n\
         </label>\n<div class=\"batch-table__toolbar__actions\">\n{actions}</div>\n</div>\n\
         <div class=\"batch-table__body\">\n{body}</div>\n</div>\n</form>{}\n",
        escape_once_html(view.batch_path),
        view.pagination
    )
}
