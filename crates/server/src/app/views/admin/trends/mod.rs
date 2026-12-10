pub mod links;
pub mod statuses;
pub mod tags;

use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::views_i18n::t;
use crate::config::propshaft::Assets;
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};

pub struct Button<'a> {
    pub name: &'a str,
    pub icon: &'a str,
    pub label: &'a str,
    pub confirm: &'a str,
}

pub fn review_filters(locale: &str, links: &[String]) -> String {
    let items: String = links
        .iter()
        .map(|link| format!("<li>{link}</li>\n"))
        .collect();
    format!(
        "<div class=\"filter-subset\">\n<strong>{}</strong>\n<ul>\n{items}</ul>\n</div>\n",
        escape_once_html(t(locale, "admin.tags.review"))
    )
}

pub fn pending_label(locale: &str, count: i64) -> String {
    format!(
        "{} ({count})",
        escape_once_html(t(locale, "admin.accounts.moderation.pending"))
    )
}

pub fn carried_hidden(keys: &[&str], carried: &[(String, String)]) -> String {
    carried_fields(keys, carried, |key, value| {
        action_view::hidden_field_tag(key, Some(value))
    })
}

pub fn builder_carried_hidden(keys: &[&str], carried: &[(String, String)]) -> String {
    carried_fields(keys, carried, |key, value| {
        action_view::builder_hidden_field(key, Some(value))
    })
}

fn carried_fields(
    keys: &[&str],
    carried: &[(String, String)],
    field: impl Fn(&str, &str) -> String,
) -> String {
    keys.iter()
        .map(|key| {
            match carried
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value.as_str())
            {
                Some(value) => format!("{}\n", field(key, value)),
                None => "\n".to_owned(),
            }
        })
        .collect()
}

pub fn toolbar(assets: &Assets, buttons: &[Button<'_>]) -> String {
    let rendered: String = buttons
        .iter()
        .map(|button| {
            format!(
                "{}\n",
                action_view::tag(
                    "button",
                    Some(&Content::safe(format!(
                        "{}{}",
                        material_symbol(assets, button.icon),
                        escape_once_html(button.label)
                    ))),
                    &[
                        ("name".to_owned(), AttrValue::str(button.name)),
                        ("type".to_owned(), AttrValue::str("submit")),
                        ("class".to_owned(), AttrValue::str("table-action-link")),
                        ("data-confirm".to_owned(), AttrValue::str(button.confirm)),
                    ],
                )
            )
        })
        .collect();

    format!(
        "<div class=\"batch-table__toolbar\">\n\
         <label class=\"batch-table__toolbar__select batch-checkbox-all\">\n\
         <input type=\"checkbox\" name=\"batch_checkbox_all\" id=\"batch_checkbox_all\" />\n\
         </label>\n<div class=\"batch-table__toolbar__actions\">\n{rendered}</div>\n</div>\n"
    )
}

pub fn row_classes(requires_review: bool, trendable: bool) -> String {
    if requires_review {
        " batch-table__row--attention".to_owned()
    } else if !trendable {
        " batch-table__row--muted".to_owned()
    } else {
        String::new()
    }
}

pub fn sanitized_field_id(name: &str) -> String {
    let mut out = String::new();
    for character in name.trim_end_matches("[]").chars() {
        match character {
            ']' => {}
            '-' | ':' | '.' => out.push(character),
            _ if character.is_ascii_alphanumeric() => out.push(character),
            _ => out.push('_'),
        }
    }
    out.trim_end_matches('_').to_owned()
}

pub fn checkbox(name: &str, id: i64) -> String {
    action_view::self_closing(
        "input",
        &[
            ("type".to_owned(), AttrValue::str("checkbox")),
            ("value".to_owned(), AttrValue::Str(id.to_string())),
            ("name".to_owned(), AttrValue::str(name)),
            (
                "id".to_owned(),
                AttrValue::Str(format!("{}_{id}", sanitized_field_id(name))),
            ),
        ],
    )
}

pub struct BatchForm<'a> {
    pub assets: &'a Assets,
    pub action: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub page: &'a str,
    pub carried: &'a [(String, String)],
    pub pagination: &'a str,
}

pub fn batch_form(
    form: &BatchForm<'_>,
    keys: &[&str],
    buttons: &[Button<'_>],
    body: &str,
) -> String {
    let BatchForm {
        assets,
        action,
        authenticity_token,
        page,
        carried,
        pagination,
    } = *form;
    let token = match authenticity_token {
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

    format!(
        "<form action=\"{}\" accept-charset=\"UTF-8\" method=\"post\">{token}{}\n{}\
         <div class=\"batch-table\">\n{}<div class=\"batch-table__body\">\n{body}</div>\n</div>\n</form>{pagination}\n",
        escape_once_html(action),
        action_view::hidden_field_tag("page", Some(page)),
        carried_hidden(keys, carried),
        toolbar(assets, buttons),
    )
}
