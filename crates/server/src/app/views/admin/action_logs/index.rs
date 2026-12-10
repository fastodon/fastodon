use crate::app::views::views_i18n::{t, title};
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};

pub struct Index<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub target_account_id: Option<&'a str>,
    pub accounts: &'a [(i64, String)],
    pub account_id: Option<&'a str>,
    pub action_types: &'a [(String, &'static str)],
    pub action_type: Option<&'a str>,
    pub items: &'a [String],
    pub pagination: &'a str,
}

pub fn page_title(locale: &str) -> String {
    title(locale, "admin.action_logs.title")
}

fn option(label: &str, value: &str, selected: bool) -> String {
    let mut attributes = Vec::new();
    if selected {
        attributes.push(("selected".to_owned(), AttrValue::str("selected")));
    }
    attributes.push(("value".to_owned(), AttrValue::str(value)));
    action_view::tag("option", Some(&Content::text(label)), &attributes)
}

fn select(name: &str, prompt: &str, options: Vec<String>) -> String {
    let mut body = option(prompt, "", false);
    for rendered in options {
        body.push('\n');
        body.push_str(&rendered);
    }
    action_view::tag(
        "select",
        Some(&Content::safe(body)),
        &[
            ("name".to_owned(), AttrValue::str(name)),
            ("id".to_owned(), AttrValue::str(name)),
        ],
    )
}

fn subset(label: &str, control: &str) -> String {
    format!(
        "<div class=\"filter-subset filter-subset--with-select\">\n<strong>{}</strong>\n\
         <div class=\"input select optional\">\n{control}\n</div>\n</div>\n",
        escape_once_html(label)
    )
}

pub fn render(view: &Index<'_>) -> String {
    let prompt = t(view.locale, "admin.accounts.moderation.all");

    let accounts = select(
        "account_id",
        prompt,
        view.accounts
            .iter()
            .map(|(id, username)| {
                let value = id.to_string();
                option(username, &value, view.account_id == Some(value.as_str()))
            })
            .collect(),
    );

    let actions = select(
        "action_type",
        prompt,
        view.action_types
            .iter()
            .map(|(label, value)| option(label, value, view.action_type == Some(*value)))
            .collect(),
    );

    let hidden = match view.target_account_id {
        Some(value) => action_view::self_closing(
            "input",
            &[
                ("type".to_owned(), AttrValue::str("hidden")),
                ("name".to_owned(), AttrValue::str("target_account_id")),
                ("id".to_owned(), AttrValue::str("target_account_id")),
                ("value".to_owned(), AttrValue::str(value)),
            ],
        ),
        None => String::new(),
    };

    let list = if view.items.is_empty() {
        format!(
            "<div class=\"muted-hint center-text\">\n{}\n</div>\n",
            escape_once_html(t(view.locale, "admin.action_logs.empty"))
        )
    } else {
        format!(
            "<div class=\"report-notes\">\n{}\n</div>\n",
            view.items.concat()
        )
    };

    format!(
        "<form class=\"simple_form\" action=\"{}\" accept-charset=\"UTF-8\" \
         method=\"get\">{hidden}\n<div class=\"filters\">\n{}{}</div>\n</form>\
         {list}{}\n",
        escape_once_html(view.url),
        subset(
            t(view.locale, "admin.action_logs.filter_by_user"),
            &accounts
        ),
        subset(
            t(view.locale, "admin.action_logs.filter_by_action"),
            &actions
        ),
        view.pagination
    )
}
