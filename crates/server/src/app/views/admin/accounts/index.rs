use std::collections::HashMap;

use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::views_i18n::{t, t_count, title};
use crate::config::propshaft::Assets;
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};

pub struct Index<'a> {
    pub locale: &'a str,
    pub search_url: &'a str,
    pub reset_path: &'a str,
    pub batch_path: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub params: &'a HashMap<String, String>,
    pub moderation_options: &'a [(String, &'static str)],
    pub roles: &'a [(i64, String)],
    pub items: &'a [String],
    pub any_pending: bool,
    pub total_count: i64,
    pub nothing_here: &'a str,
    pub pagination: &'a str,
    pub assets: &'a Assets,
}

pub fn page_title(locale: &str) -> String {
    title(locale, "admin.accounts.title")
}

fn option(label: &str, value: &str, selected: bool, safe: bool) -> String {
    let mut attributes = Vec::new();
    if selected {
        attributes.push(("selected".to_owned(), AttrValue::str("selected")));
    }
    attributes.push(("value".to_owned(), AttrValue::str(value)));
    let content = if safe {
        Content::safe(label)
    } else {
        Content::text(label)
    };
    action_view::tag("option", Some(&content), &attributes)
}

fn select(name: &str, options: &[String]) -> String {
    action_view::tag(
        "select",
        Some(&Content::safe(options.join("\n"))),
        &[
            ("name".to_owned(), AttrValue::str(name)),
            ("id".to_owned(), AttrValue::str(name)),
        ],
    )
}

fn subset(label: &str, control: &str, optional: bool) -> String {
    format!(
        "<div class=\"filter-subset filter-subset--with-select\">\n<strong>{}</strong>\n\
         <div class=\"input select{}\">\n{control}\n</div>\n</div>\n",
        escape_once_html(label),
        if optional { " optional" } else { "" }
    )
}

fn text_field(view: &Index<'_>, key: &str) -> String {
    let mut attributes = Vec::new();
    if let Some(value) = view.params.get(key) {
        attributes.push(("value".to_owned(), AttrValue::str(value)));
    }
    attributes.extend([
        ("class".to_owned(), AttrValue::str("string optional")),
        (
            "placeholder".to_owned(),
            AttrValue::str(t(view.locale, &format!("admin.accounts.{key}"))),
        ),
        ("type".to_owned(), AttrValue::str("text")),
        ("name".to_owned(), AttrValue::str(key)),
        ("id".to_owned(), AttrValue::str(key)),
    ]);
    format!(
        "<div class=\"input string optional\">\n{}\n</div>\n",
        action_view::self_closing("input", &attributes)
    )
}

fn hidden(name: &str, value: &str) -> String {
    format!("{}\n", action_view::hidden_field_tag(name, Some(value)))
}

fn action_button(view: &Index<'_>, name: &str, icon: &str, key: &str) -> String {
    action_view::tag(
        "button",
        Some(&Content::safe(format!(
            "{}{}",
            material_symbol(view.assets, icon),
            escape_once_html(t(view.locale, key))
        ))),
        &[
            ("name".to_owned(), AttrValue::str(name)),
            ("type".to_owned(), AttrValue::str("submit")),
            ("class".to_owned(), AttrValue::str("table-action-link")),
            (
                "data-confirm".to_owned(),
                AttrValue::str(t(view.locale, "admin.reports.are_you_sure")),
            ),
        ],
    )
}

pub fn render(view: &Index<'_>) -> String {
    let selected = |key: &str, value: &str| view.params.get(key).map(String::as_str) == Some(value);
    let location_options = vec![
        option(t(view.locale, "generic.all"), "", false, false),
        option(
            t(view.locale, "admin.accounts.location.local"),
            "local",
            selected("origin", "local"),
            false,
        ),
        option(
            t(view.locale, "admin.accounts.location.remote"),
            "remote",
            selected("origin", "remote"),
            false,
        ),
    ];
    let mut moderation_options = vec![option(t(view.locale, "generic.all"), "", false, false)];
    moderation_options.extend(
        view.moderation_options
            .iter()
            .map(|(label, value)| option(label, value, selected("status", value), true)),
    );
    let mut role_options = vec![option(
        t(view.locale, "admin.accounts.moderation.all"),
        "",
        false,
        false,
    )];
    role_options.extend(view.roles.iter().map(|(id, name)| {
        let id = id.to_string();
        option(name, &id, selected("role_ids", &id), false)
    }));
    let order_options = vec![
        option(
            t(view.locale, "relationships.most_recent"),
            "recent",
            selected("order", "recent"),
            false,
        ),
        option(
            t(view.locale, "relationships.last_active"),
            "active",
            selected("order", "active"),
            false,
        ),
    ];
    let mut fields = String::new();
    for key in ["username", "by_domain", "display_name", "email", "ip"] {
        if key != "by_domain" || selected("origin", "remote") {
            fields.push_str(&text_field(view, key));
        }
    }
    let reset = action_view::link_to(
        Some(&Content::text(t(view.locale, "admin.accounts.reset"))),
        view.reset_path,
        &[(
            "class".to_owned(),
            AttrValue::str("button button--dangerous"),
        )],
    );
    let token = view
        .authenticity_token
        .map(|value| hidden("authenticity_token", value))
        .unwrap_or_default();
    let page = view.params.get("page").map(String::as_str).unwrap_or("1");
    let mut filters = String::new();
    for key in crate::models::record_filters::account::KEYS {
        if let Some(value) = view.params.get(key).filter(|value| !value.is_empty()) {
            filters.push_str(&hidden(key, value));
        } else {
            filters.push('\n');
        }
    }
    let mut actions = String::new();
    if view.any_pending {
        actions.push_str(&action_button(
            view,
            "approve",
            "check",
            "admin.accounts.approve",
        ));
        actions.push('\n');
        actions.push_str(&action_button(
            view,
            "reject",
            "close",
            "admin.accounts.reject",
        ));
        actions.push('\n');
    }
    actions.push_str(&action_button(
        view,
        "suspend",
        "lock",
        "admin.accounts.perform_full_suspension",
    ));
    let select_all = if view.total_count > view.items.len() as i64 {
        format!(
            "<div class=\"batch-table__select-all\">\n<div class=\"not-selected active\">\n\
             <span>{}</span>\n<button type=\"button\">{}</button>\n</div>\n\
             <div class=\"selected\">\n<span>{}</span>\n<button type=\"button\">{}</button>\n\
             </div>\n</div>\n",
            t_count(
                view.locale,
                "generic.all_items_on_page_selected_html",
                view.items.len() as i64
            ),
            escape_once_html(&t_count(
                view.locale,
                "generic.select_all_matching_items",
                view.total_count,
            )),
            t_count(
                view.locale,
                "generic.all_matching_items_selected_html",
                view.total_count,
            ),
            escape_once_html(t(view.locale, "generic.deselect")),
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
        "<form class=\"simple_form\" action=\"{}\" accept-charset=\"UTF-8\" method=\"get\"><div class=\"filters\">\n\
         {}{}{}{}</div>\n<div class=\"fields-group\">\n{fields}</div>\n\
         <div class=\"actions\">\n<button class=\"button\">{}</button>\n{reset}\n</div>\n</form>\
         <hr class=\"spacer\">\n<form action=\"{}\" accept-charset=\"UTF-8\" method=\"post\">{token}\
         {}{}{filters}<div class=\"batch-table\">\n<div class=\"batch-table__toolbar\">\n\
         <label class=\"batch-table__toolbar__select batch-checkbox-all\">\n\
         <input type=\"checkbox\" name=\"batch_checkbox_all\" id=\"batch_checkbox_all\" />\n\
         </label>\n<div class=\"batch-table__toolbar__actions\">\n{actions}\n</div>\n</div>\n\
         {select_all}<div class=\"batch-table__body\">\n{body}</div>\n</div>\n</form>{}\n",
        escape_once_html(view.search_url),
        subset(
            t(view.locale, "admin.accounts.location.title"),
            &select("origin", &location_options),
            true,
        ),
        subset(
            t(view.locale, "admin.accounts.moderation.title"),
            &select("status", &moderation_options),
            true,
        ),
        subset(
            t(view.locale, "admin.accounts.role"),
            &select("role_ids", &role_options),
            true,
        ),
        subset(
            t(view.locale, "generic.order_by"),
            &select("order", &order_options),
            false,
        ),
        escape_once_html(t(view.locale, "admin.accounts.search")),
        escape_once_html(view.batch_path),
        hidden("page", page),
        hidden("select_all_matching", "0"),
        view.pagination,
    )
}
