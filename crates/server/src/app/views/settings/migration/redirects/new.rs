use crate::app::views::settings::migrations::show::challenge_input;
use crate::app::views::views_i18n::{t, title};
use crate::vendor::action_view::{escape_once_html, AttrValue};
use crate::vendor::simple_form::{self, Form, Input, Kind, Record};

pub const OBJECT_NAME: &str = "form_redirect";

pub const DOM_CLASS: &str = "form_redirect";

pub struct New<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub error_messages: &'a str,
    pub with_password: bool,
    pub acct: Option<&'a str>,
    pub acct_errors: &'a [String],
    pub challenge_errors: &'a [String],
}

pub fn page_title(locale: &str) -> String {
    title(locale, "settings.migrate")
}

const WARNINGS: [&str; 3] = [
    "migrations.warning.redirect",
    "migrations.warning.other_data",
    "migrations.warning.disabled_account",
];

pub fn render(view: &New<'_>) -> String {
    let items: String = WARNINGS
        .iter()
        .map(|key| {
            format!(
                "<li class=\"warning-hint\">{}</li>\n",
                escape_once_html(t(view.locale, key))
            )
        })
        .collect();

    let mut acct = Input::new(OBJECT_NAME, "acct", Kind::String, "with_block_label");
    acct.label =
        simple_form::translate(view.locale, "labels.account_migration.acct").map(str::to_owned);
    acct.hint =
        simple_form::translate(view.locale, "hints.account_migration.acct").map(escape_once_html);
    // `validates :acct, presence: true`
    acct.required_class_only = true;
    acct.value = view.acct.map(str::to_owned);
    acct.errors = view.acct_errors.to_vec();
    acct.input_html = vec![
        ("autocapitalize".to_owned(), AttrValue::str("none")),
        ("autocorrect".to_owned(), AttrValue::str("off")),
    ];

    let challenge = challenge_input(
        view.locale,
        OBJECT_NAME,
        view.with_password,
        false,
        view.challenge_errors,
    );

    let body = format!(
        "<p class=\"hint\">{}</p>\n<ul class=\"hint\">\n{items}</ul>\n<hr class=\"spacer\">\n{}\n\
         <div class=\"fields-row\">\n\
         <div class=\"fields-row__column fields-group fields-row__column-6\">\n{}\n</div>\n\
         <div class=\"fields-row__column fields-group fields-row__column-6\">\n{}\n</div>\n</div>\n\
         <div class=\"actions\">\n{}\n</div>\n",
        escape_once_html(t(view.locale, "migrations.warning.before")),
        view.error_messages,
        simple_form::render(&acct),
        simple_form::render(&challenge),
        simple_form::button_with(
            "button",
            t(view.locale, "migrations.set_redirect"),
            "submit",
            Some("button button--destructive"),
            false,
        ),
    );

    simple_form::form_for(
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
        &body,
    )
}
