//! `admin/moderation_subscriptions/new`.

use crate::app::views::admin::moderation_subscriptions::DOM_CLASS;
use crate::app::views::views_i18n::{t, title};
use crate::vendor::simple_form::{self, Form, Record};

pub struct New<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub error_messages: &'a str,
    /// The rendered `_form`.
    pub fields: &'a str,
}

pub fn page_title(locale: &str) -> String {
    title(locale, "admin.moderation_subscriptions.new.title")
}

pub fn render(view: &New<'_>) -> String {
    let body = format!(
        "{}\n{}\n<div class=\"actions\">\n{}\n</div>\n",
        view.error_messages,
        view.fields,
        simple_form::button(
            "button",
            t(view.locale, "admin.moderation_subscriptions.new.create"),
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
