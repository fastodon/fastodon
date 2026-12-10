use crate::app::views::views_i18n::{t, title};
use crate::vendor::simple_form::{self, Form, Record};

pub const DOM_CLASS: &str = "custom_filter";

pub struct Edit<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub persisted_id: i64,
    pub fields: &'a str,
}

pub fn page_title(locale: &str) -> String {
    title(locale, "filters.edit.title")
}

pub fn render(view: &Edit<'_>) -> String {
    let body = format!(
        "{}\n<div class=\"actions\">\n{}\n</div>\n",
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
