//! `admin/moderation_subscriptions/edit`.

use crate::app::views::admin::moderation_subscriptions::{subscription_title, DOM_CLASS};
use crate::app::views::views_i18n::t;
use crate::vendor::simple_form::{self, Form, Record};

pub struct Edit<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub persisted_id: i64,
    pub error_messages: &'a str,
    /// The rendered `_form`.
    pub fields: &'a str,
}

/// The title names the subscription as the form assigned it.
pub fn page_title(locale: &str, name: Option<&str>) -> String {
    subscription_title(locale, name)
}

pub fn render(view: &Edit<'_>) -> String {
    let body = format!(
        "{}\n{}\n<div class=\"actions\">\n{}\n</div>\n",
        view.error_messages,
        view.fields,
        simple_form::button("button", t(view.locale, "generic.save_changes"), "submit")
    );

    simple_form::form_for(
        &Form {
            record: Record::Model {
                dom_class: DOM_CLASS,
                persisted_id: Some(view.persisted_id),
            },
            as_name: None,
            url: view.url,
            html: Vec::new(),
            authenticity_token: view.authenticity_token,
        },
        &body,
    )
}
