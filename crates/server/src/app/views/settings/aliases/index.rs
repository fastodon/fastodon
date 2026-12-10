use crate::app::views::views_i18n::{t, title};
use crate::vendor::action_view::{escape_once_html, AttrValue};
use crate::vendor::simple_form::{self, Form, Input, Kind, Record};

pub const OBJECT_NAME: &str = "account_alias";

pub const DOM_CLASS: &str = "account_alias";

pub struct Entry<'a> {
    pub pretty_acct: &'a str,
    pub delete_link: &'a str,
}

pub struct Index<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub error_messages: &'a str,
    /// The form record's `acct`; a new `AccountAlias` holds the column default, "".
    pub acct: &'a str,
    pub acct_errors: &'a [String],
    pub entries: &'a [Entry<'a>],
}

pub fn page_title(locale: &str) -> String {
    title(locale, "settings.aliases")
}

pub fn render(view: &Index<'_>) -> String {
    let mut acct = Input::new(OBJECT_NAME, "acct", Kind::String, "with_block_label");
    acct.label = simple_form::translate_from_namespace(
        view.locale,
        "labels",
        &["account_alias"],
        None,
        "acct",
    )
    .map(str::to_owned);
    acct.hint = simple_form::translate_from_namespace(
        view.locale,
        "hints",
        &["account_alias"],
        None,
        "acct",
    )
    .map(escape_once_html);
    // `validates :acct, presence: true`
    acct.required_class_only = true;
    acct.value = Some(view.acct.to_owned());
    acct.errors = view.acct_errors.to_vec();
    acct.input_html = vec![
        ("autocapitalize".to_owned(), AttrValue::str("none")),
        ("autocorrect".to_owned(), AttrValue::str("off")),
    ];

    let form_body = format!(
        "{}\n<p class=\"hint\">{}</p>\n<hr class=\"spacer\">\n\
         <div class=\"fields-group\">\n{}\n</div>\n<div class=\"actions\">\n{}\n</div>\n",
        view.error_messages,
        t(view.locale, "aliases.hint_html"),
        simple_form::render(&acct),
        simple_form::button_with(
            "button",
            t(view.locale, "aliases.add_new"),
            "submit",
            Some("button"),
            false,
        ),
    );

    let form = simple_form::form_for(
        &Form {
            record: Record::Model {
                dom_class: DOM_CLASS,
                persisted_id: None,
            },
            as_name: None,
            url: view.url,
            html: Vec::new(),
            authenticity_token: view.authenticity_token,
        },
        &form_body,
    );

    let rows = if view.entries.is_empty() {
        format!(
            "<tr>\n<td class=\"muted-hint\" colspan=\"2\">{}</td>\n</tr>\n",
            escape_once_html(t(view.locale, "aliases.empty"))
        )
    } else {
        view.entries
            .iter()
            .map(|entry| {
                format!(
                    "<tr>\n<td>{}</td>\n<td>{}</td>\n</tr>\n",
                    escape_once_html(entry.pretty_acct),
                    entry.delete_link
                )
            })
            .collect()
    };

    format!(
        "{form}<hr class=\"spacer\">\n<div class=\"table-wrapper\">\n\
         <table class=\"table inline-table\">\n<thead>\n<tr>\n<th>{}</th>\n<th></th>\n</tr>\n\
         </thead>\n<tbody>\n{rows}</tbody>\n</table>\n</div>\n",
        escape_once_html(
            simple_form::translate(view.locale, "labels.account_alias.acct").unwrap_or_default()
        )
    )
}
