use crate::app::views::admin::announcements::DOM_CLASS;
use crate::app::views::views_i18n::{t, title};
use crate::vendor::action_view::AttrValue;
use crate::vendor::simple_form::{self, Form, Record};

pub const TITLE_KEY: &str = "admin.announcements.new.title";

pub const CREATE_KEY: &str = "admin.announcements.new.create";

pub struct New<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub error_messages: &'a str,
    pub fields: &'a str,
}

pub fn page_title(locale: &str) -> String {
    title(locale, TITLE_KEY)
}

pub fn render(view: &New<'_>) -> String {
    let body = format!(
        "{}\n{}\n<div class=\"actions\">\n{}\n</div>\n",
        view.error_messages,
        view.fields,
        simple_form::button("button", t(view.locale, CREATE_KEY), "submit")
    );

    simple_form::form_for(
        &Form {
            record: Record::Model {
                dom_class: DOM_CLASS,
                persisted_id: None,
            },
            as_name: None,
            url: view.url,
            html: vec![("novalidate".to_owned(), AttrValue::Boolean(false))],
            authenticity_token: view.authenticity_token,
        },
        &body,
    )
}
