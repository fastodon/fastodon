use crate::app::views::admin::domain_blocks::form::{self, Fields};
use crate::app::views::admin::domain_blocks::DOM_CLASS;
use crate::app::views::views_i18n::{t, title};
use crate::vendor::simple_form::{self, Form, Record};

pub const TITLE_KEY: &str = "admin.domain_blocks.edit";

pub struct Edit<'a> {
    pub id: i64,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub error_messages: &'a str,
    pub fields: &'a Fields<'a>,
}

pub fn page_title(locale: &str) -> String {
    title(locale, TITLE_KEY)
}

pub fn render(view: &Edit<'_>) -> String {
    let body = format!(
        "{}\n{}\n<div class=\"actions\">\n{}\n</div>\n",
        view.error_messages,
        form::render(view.fields),
        simple_form::button(
            "button",
            t(view.fields.locale, "generic.save_changes"),
            "submit"
        )
    );

    simple_form::form_for(
        &Form {
            record: Record::Model {
                dom_class: DOM_CLASS,
                persisted_id: Some(view.id),
            },
            as_name: None,
            url: view.url,
            html: Vec::new(),
            authenticity_token: view.authenticity_token,
        },
        &body,
    )
}
