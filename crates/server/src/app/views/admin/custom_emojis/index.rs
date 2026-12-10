use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::admin::custom_emojis::{
    BATCH_OBJECT_NAME, FILTER_HIDDEN_FIELDS, FILTER_KEYS,
};
use crate::app::views::views_i18n::{t, title};
use crate::config::propshaft::Assets;
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};

pub struct Batch<'a> {
    pub name: &'a str,
    pub icon: &'a str,
    pub label: &'a str,
}

pub struct Index<'a> {
    pub locale: &'a str,
    pub assets: &'a Assets,
    pub search_url: &'a str,
    pub reset_path: &'a str,
    pub batch_path: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub carried: &'a [(String, String)],
    pub page: &'a str,
    pub location_links: &'a [String],
    pub search_fields: &'a [(&'a str, Option<String>)],
    pub buttons: &'a [Batch<'a>],
    pub local: bool,
    pub categories: &'a [(String, String)],
    pub items: &'a [String],
    pub nothing_here: &'a str,
    pub pagination: &'a str,
}

pub fn page_title(locale: &str) -> String {
    title(locale, "admin.custom_emojis.title")
}

pub fn heading_actions(locale: &str, can_create: bool, new_path: &str) -> String {
    if !can_create {
        return String::new();
    }
    format!(
        "{}\n",
        action_view::link_to(
            Some(&Content::text(t(locale, "admin.custom_emojis.upload"))),
            new_path,
            &[("class".to_owned(), AttrValue::str("button"))],
        )
    )
}

pub fn render(view: &Index<'_>) -> String {
    let locations: String = view
        .location_links
        .iter()
        .map(|link| format!("<li>{link}</li>\n"))
        .collect();

    let fields: String = view
        .search_fields
        .iter()
        .map(|(key, value)| {
            let mut attributes: Vec<(String, AttrValue)> = Vec::new();
            if let Some(value) = value {
                attributes.push(("value".to_owned(), AttrValue::str(value)));
            }
            attributes.push(("class".to_owned(), AttrValue::str("string optional")));
            attributes.push((
                "placeholder".to_owned(),
                AttrValue::str(t(view.locale, &format!("admin.custom_emojis.{key}"))),
            ));
            attributes.push(("type".to_owned(), AttrValue::str("text")));
            attributes.push(("name".to_owned(), AttrValue::str(*key)));
            attributes.push(("id".to_owned(), AttrValue::str(*key)));
            format!(
                "<div class=\"input string optional\">\n{}\n</div>\n",
                action_view::self_closing("input", &attributes)
            )
        })
        .collect();

    let reset = action_view::link_to(
        Some(&Content::text(t(view.locale, "admin.accounts.reset"))),
        view.reset_path,
        &[(
            "class".to_owned(),
            AttrValue::str("button button--dangerous"),
        )],
    );

    let buttons: String = view
        .buttons
        .iter()
        .map(|button| {
            let body = format!(
                "{}{}",
                material_symbol(view.assets, button.icon),
                escape_once_html(button.label)
            );
            format!(
                "{}\n",
                action_view::tag(
                    "button",
                    Some(&Content::safe(body)),
                    &[
                        ("name".to_owned(), AttrValue::str(button.name)),
                        ("type".to_owned(), AttrValue::str("submit")),
                        ("class".to_owned(), AttrValue::str("table-action-link")),
                        (
                            "data-confirm".to_owned(),
                            AttrValue::str(t(view.locale, "admin.reports.are_you_sure")),
                        ),
                    ],
                )
            )
        })
        .collect();

    let category_form = if view.local {
        let mut options = vec![action_view::tag(
            "option",
            Some(&Content::text(t(
                view.locale,
                "admin.custom_emojis.assign_category",
            ))),
            &[("value".to_owned(), AttrValue::str(""))],
        )];
        for (name, id) in view.categories {
            options.push(action_view::tag(
                "option",
                Some(&Content::text(name)),
                &[("value".to_owned(), AttrValue::str(id))],
            ));
        }
        let select = action_view::tag(
            "select",
            Some(&Content::safe(options.join("\n"))),
            &[
                (
                    "name".to_owned(),
                    AttrValue::Str(format!("{BATCH_OBJECT_NAME}[category_id]")),
                ),
                (
                    "id".to_owned(),
                    AttrValue::Str(format!("{BATCH_OBJECT_NAME}_category_id")),
                ),
            ],
        );
        let text = action_view::self_closing(
            "input",
            &[
                (
                    "aria-label".to_owned(),
                    AttrValue::str(t(view.locale, "admin.custom_emojis.create_new_category")),
                ),
                ("class".to_owned(), AttrValue::str("string optional")),
                (
                    "placeholder".to_owned(),
                    AttrValue::str(t(view.locale, "admin.custom_emojis.create_new_category")),
                ),
                ("type".to_owned(), AttrValue::str("text")),
                (
                    "name".to_owned(),
                    AttrValue::Str(format!("{BATCH_OBJECT_NAME}[category_name]")),
                ),
                (
                    "id".to_owned(),
                    AttrValue::Str(format!("{BATCH_OBJECT_NAME}_category_name")),
                ),
            ],
        );
        format!(
            "<div class=\"batch-table__form simple_form\">\n<div class=\"fields-row\">\n\
             <div class=\"fields-group fields-row__column fields-row__column-6\">\n\
             <div class=\"input select optional\">\n<div class=\"label_input\">\n{select}\n\
             </div>\n</div>\n</div>\n\
             <div class=\"fields-group fields-row__column fields-row__column-6\">\n\
             <div class=\"input string optional\">\n<div class=\"label_input\">\n{text}\n\
             </div>\n</div>\n</div>\n</div>\n</div>\n"
        )
    } else {
        String::new()
    };

    let body = if view.items.is_empty() {
        format!("{}\n", view.nothing_here)
    } else {
        format!("{}\n", view.items.concat())
    };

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

    let page_hidden = action_view::self_closing(
        "input",
        &[
            ("type".to_owned(), AttrValue::str("hidden")),
            ("name".to_owned(), AttrValue::str("page")),
            ("id".to_owned(), AttrValue::str("page")),
            ("value".to_owned(), AttrValue::str(view.page)),
        ],
    );

    format!(
        "<div class=\"filters\">\n<div class=\"filter-subset\">\n<strong>{}</strong>\n<ul>\n\
         {locations}</ul>\n</div>\n</div>\n\
         <form class=\"simple_form\" action=\"{}\" accept-charset=\"UTF-8\" \
         method=\"get\"><div class=\"fields-group\">\n{}{fields}\
         <div class=\"actions\">\n<button class=\"button\">{}</button>\n{reset}\n</div>\n</div>\n</form>\
         <form action=\"{}\" accept-charset=\"UTF-8\" method=\"post\">{token}\
         {page_hidden}\n{}<div class=\"batch-table\">\n<div class=\"batch-table__toolbar\">\n\
         <label class=\"batch-table__toolbar__select batch-checkbox-all\">\n\
         <input type=\"checkbox\" name=\"batch_checkbox_all\" id=\"batch_checkbox_all\" />\n\
         </label>\n<div class=\"batch-table__toolbar__actions\">\n{buttons}</div>\n</div>\n\
         {category_form}<div class=\"batch-table__body\">\n{body}</div>\n</div>\n</form>{}\n",
        escape_once_html(t(view.locale, "admin.accounts.location.title")),
        escape_once_html(view.search_url),
        crate::app::views::admin::trends::builder_carried_hidden(&FILTER_HIDDEN_FIELDS, view.carried),
        escape_once_html(t(view.locale, "admin.accounts.search")),
        escape_once_html(view.batch_path),
        crate::app::views::admin::trends::carried_hidden(&FILTER_KEYS, view.carried),
        view.pagination
    )
}
