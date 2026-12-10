use crate::app::views::views_i18n::t;
use crate::vendor::action_view::{escape_once_html, AttrValue};
use crate::vendor::simple_form::{self, Form, Input, Kind, Record};

pub const OBJECT_NAME: &str = "report_note";

pub const DOM_CLASS: &str = "report_note";

pub struct NoteForm<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub report_id: i64,
    pub error_messages: &'a str,
    pub content: Option<&'a str>,
    pub autofocus: bool,
    pub unresolved: bool,
}

pub fn render(view: &NoteForm<'_>) -> String {
    let mut report_id = Input::new(OBJECT_NAME, "report_id", Kind::Hidden, "default");
    report_id.value = Some(view.report_id.to_string());

    let mut content = Input::new(OBJECT_NAME, "content", Kind::Text, "default");
    content.show_label = false;
    content.required_class_only = true;
    content.value = view.content.map(str::to_owned);
    content.input_html = vec![
        (
            "placeholder".to_owned(),
            AttrValue::str(t(view.locale, "admin.reports.notes.placeholder")),
        ),
        (
            "maxlength".to_owned(),
            AttrValue::Str(crate::models::report_note::CONTENT_SIZE_LIMIT.to_string()),
        ),
        ("rows".to_owned(), AttrValue::str("6")),
    ];
    if view.autofocus {
        content.autofocus = true;
    }

    let first = if view.unresolved {
        simple_form::button(
            "create_and_resolve",
            t(view.locale, "admin.reports.notes.create_and_resolve"),
            "submit",
        )
    } else {
        simple_form::button(
            "create_and_unresolve",
            t(view.locale, "admin.reports.notes.create_and_unresolve"),
            "submit",
        )
    };

    let body = format!(
        "{}\n{}\n<div class=\"field-group\">\n{}\n</div>\n<div class=\"actions\">\n{first}\n{}\n</div>\n",
        simple_form::render(&report_id),
        view.error_messages,
        simple_form::render(&content),
        simple_form::button(
            "button",
            t(view.locale, "admin.reports.notes.create"),
            "submit"
        ),
    );

    let _ = escape_once_html("");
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
