use crate::app::views::admin::ip_blocks::{DOM_CLASS, OBJECT_NAME};
use crate::app::views::views_i18n::{t, title};
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};
use crate::vendor::simple_form::{self, Form, Input, Kind, Record};

pub const EXPIRATION_DURATIONS: [i64; 6] = crate::models::ip_block::EXPIRATION_DURATIONS;

pub struct New<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub ip: Option<&'a str>,
    pub expires_in: Option<i64>,
    pub severity: Option<&'a str>,
    pub comment: Option<&'a str>,
    pub ip_errors: &'a [String],
    pub error_messages: &'a str,
}

pub fn page_title(locale: &str) -> String {
    title(locale, "admin.ip_blocks.new.title")
}

pub fn severity_label(locale: &str, severity: &str) -> String {
    format!(
        "{}{}",
        escape_once_html(
            simple_form::translate(locale, &format!("labels.ip_block.severities.{severity}"))
                .unwrap_or_default()
        ),
        action_view::tag(
            "span",
            Some(&Content::text(
                simple_form::translate(locale, &format!("hints.ip_block.severities.{severity}"))
                    .unwrap_or_default()
            )),
            &[("class".to_owned(), AttrValue::str("hint"))],
        )
    )
}

pub fn render(view: &New<'_>) -> String {
    let mut ip = Input::new(OBJECT_NAME, "ip", Kind::String, "with_block_label");
    ip.translate_label_and_hint(view.locale);
    ip.required_class_only = true;
    ip.value = view.ip.map(str::to_owned);
    ip.errors = view.ip_errors.to_vec();
    ip.input_html = vec![("placeholder".to_owned(), AttrValue::str("192.0.2.0/24"))];

    let mut expires_in = Input::new(OBJECT_NAME, "expires_in", Kind::Select, "with_block_label");
    expires_in.translate_label_and_hint(view.locale);
    expires_in.collection = EXPIRATION_DURATIONS
        .iter()
        .map(|seconds| {
            (
                t(
                    view.locale,
                    &format!("admin.ip_blocks.expires_in.{seconds}"),
                )
                .to_owned(),
                seconds.to_string(),
            )
        })
        .collect();
    expires_in.value = view.expires_in.map(|value| value.to_string());

    let mut severity = Input::new(
        OBJECT_NAME,
        "severity",
        Kind::RadioButtons,
        "with_block_label",
    );
    severity.translate_label_and_hint(view.locale);
    severity.collection = crate::models::ip_block::Severity::ALL
        .iter()
        .map(|value| {
            (
                severity_label(view.locale, value.name()),
                value.name().to_owned(),
            )
        })
        .collect();
    severity.required_class_only = true;
    severity.collection_html_labels = true;
    severity.value = view.severity.map(str::to_owned);

    let mut comment = Input::new(OBJECT_NAME, "comment", Kind::String, "with_block_label");
    comment.translate_label_and_hint(view.locale);
    comment.value = Some(view.comment.unwrap_or_default().to_owned());

    let body = format!(
        "{}\n<div class=\"fields-group\">\n{}\n</div>\n\
         <div class=\"fields-group\">\n{}\n</div>\n\
         <div class=\"fields-group\">\n{}\n</div>\n\
         <div class=\"fields-group\">\n{}\n</div>\n\
         <div class=\"actions\">\n{}\n</div>\n",
        view.error_messages,
        simple_form::render(&ip),
        simple_form::render(&expires_in),
        simple_form::render(&severity),
        simple_form::render(&comment),
        simple_form::button(
            "button",
            t(view.locale, "admin.ip_blocks.add_new"),
            "submit"
        )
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
