use crate::app::views::views_i18n::t;
use crate::vendor::action_view::{escape_once_html, AttrValue};
use crate::vendor::simple_form::{self, Form, Input, Kind, Record};

pub const OBJECT_NAME: &str = "form_admin_settings";

pub const DOM_CLASS: &str = "form_admin_settings";

pub struct Show<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub error_messages: &'a str,
    pub email_footer_text: Option<&'a str>,
}

pub fn page_title(locale: &str) -> String {
    format!(
        "{}\n",
        escape_once_html(t(
            locale,
            "admin.email_subscriptions.additional_footer_texts.show.title"
        ))
    )
}

pub fn render(view: &Show<'_>) -> String {
    let mut input = Input::new(
        OBJECT_NAME,
        "email_footer_text",
        Kind::Text,
        "with_block_label",
    );
    input.label = simple_form::translate_from_namespace(
        view.locale,
        "labels",
        &["form_admin_settings"],
        None,
        "email_footer_text",
    )
    .map(str::to_owned);
    input.hint = simple_form::translate_from_namespace(
        view.locale,
        "hints",
        &["form_admin_settings"],
        None,
        "email_footer_text",
    )
    .map(escape_once_html);
    input.value = view.email_footer_text.map(str::to_owned);
    input.input_html = vec![("rows".to_owned(), AttrValue::str("8"))];

    let body = format!(
        "{}\n<div class=\"fields-group\">\n{}\n</div>\n<div class=\"actions\">\n{}\n</div>\n",
        view.error_messages,
        simple_form::render(&input),
        simple_form::button("button", t(view.locale, "generic.save_changes"), "submit"),
    );

    simple_form::form_for(
        &Form {
            // `Form::AdminSettings#persisted?` is true and it has no key.
            record: Record::KeylessModel(DOM_CLASS),
            as_name: None,
            url: view.url,
            html: Vec::new(),
            authenticity_token: view.authenticity_token,
        },
        &body,
    )
}
