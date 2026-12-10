use crate::app::views::views_i18n::t;
use crate::vendor::action_view::{escape_once_html, AttrValue};
use crate::vendor::simple_form::{self, Form, Input, Kind, Record};

pub const OBJECT_NAME: &str = "terms_of_service";

pub const DOM_CLASS: &str = "terms_of_service";

pub struct Show<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub persisted_id: Option<i64>,
    pub error_messages: &'a str,
    pub text: Option<&'a str>,
    pub changelog: Option<&'a str>,
    pub effective_date: Option<(i32, u32, u32)>,
    pub start_year: i32,
    pub end_year: i32,
    pub month_names: &'a [String],
}

pub fn page_title(locale: &str) -> String {
    super::super::page_title(locale)
}

fn textarea(locale: &str, attribute: &str, value: Option<&str>) -> Input {
    let mut input = Input::new(OBJECT_NAME, attribute, Kind::Text, "with_block_label");
    input.label = simple_form::translate_from_namespace(
        locale,
        "labels",
        &["terms_of_service"],
        None,
        attribute,
    )
    .map(str::to_owned);
    input.hint = simple_form::translate_from_namespace(
        locale,
        "hints",
        &["terms_of_service"],
        None,
        attribute,
    )
    .map(escape_once_html);
    input.value = value.map(str::to_owned);
    input.input_html = vec![("rows".to_owned(), AttrValue::str("8"))];
    input
}

pub fn render(view: &Show<'_>) -> String {
    let mut text = textarea(view.locale, "text", view.text);
    // `validates :text, presence: true`; changelog's presence is conditional on `published?`,
    // which simple_form does not count.
    text.required_class_only = true;
    let changelog = textarea(view.locale, "changelog", view.changelog);

    let mut effective = Input::new(
        OBJECT_NAME,
        "effective_date",
        Kind::Date,
        "with_block_label",
    );
    effective.label = simple_form::translate_from_namespace(
        view.locale,
        "labels",
        &["terms_of_service"],
        None,
        "effective_date",
    )
    .map(str::to_owned);
    effective.hint = simple_form::translate_from_namespace(
        view.locale,
        "hints",
        &["terms_of_service"],
        None,
        "effective_date",
    )
    .map(escape_once_html);
    effective.label_for = Some(format!("{OBJECT_NAME}_effective_date_1i"));
    effective.date = view.effective_date;
    effective.start_year = view.start_year;
    effective.end_year = view.end_year;
    effective.month_names = view.month_names.to_vec();

    let body = format!(
        "{}\n<div class=\"fields-group\">\n{}\n</div>\n<div class=\"fields-group\">\n{}\n</div>\n\
         <div class=\"fields-group\">\n{}\n</div>\n<div class=\"actions\">\n{}\n{}\n</div>\n",
        view.error_messages,
        simple_form::render(&text),
        simple_form::render(&changelog),
        simple_form::render(&effective),
        simple_form::button_with_value(
            "action_type",
            "save_draft",
            t(view.locale, "admin.terms_of_service.save_draft"),
            "submit",
            Some("button button-secondary"),
        ),
        simple_form::button_with_value(
            "action_type",
            "publish",
            t(view.locale, "admin.terms_of_service.publish"),
            "submit",
            None,
        ),
    );

    simple_form::form_for(
        &Form {
            record: Record::Model {
                dom_class: DOM_CLASS,
                persisted_id: view.persisted_id,
            },
            as_name: None,
            url: view.url,
            html: vec![("method".to_owned(), AttrValue::str("put"))],
            authenticity_token: view.authenticity_token,
        },
        &body,
    )
}
