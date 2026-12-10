use crate::app::views::settings::applications::form::{self, Form as FormFields, DOM_CLASS};
use crate::app::views::views_i18n::{t, title};
use crate::vendor::simple_form::{self, Form, Record};

pub struct New<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub fields: &'a FormFields<'a>,
}

pub fn page_title(locale: &str) -> String {
    title(locale, "doorkeeper.applications.new.title")
}

pub fn render(view: &New<'_>) -> String {
    let body = format!(
        "{}\n<div class=\"actions\">\n{}\n</div>\n",
        form::render(view.fields),
        simple_form::button(
            "button",
            t(view.locale, "doorkeeper.applications.buttons.submit"),
            "submit"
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
