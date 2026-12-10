use crate::app::views::views_i18n::{t, t_with, title};
use crate::vendor::action_view::{escape_once_html, AttrValue};
use crate::vendor::simple_form::{self, Form, Input, Kind, Record};

pub const OBJECT_NAME: &str = "user";
pub const DOM_CLASS: &str = "user";

pub struct New<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub domain: &'a str,
    pub email: Option<&'a str>,
    pub email_errors: &'a [String],
    pub error_messages: &'a str,
    pub links: &'a str,
}

pub fn page_title(locale: &str) -> String {
    title(locale, "auth.reset_password")
}

pub fn render(view: &New<'_>) -> String {
    let email_label = simple_form::translate(view.locale, "labels.defaults.email").unwrap_or("");

    let mut email = Input::new(OBJECT_NAME, "email", Kind::Email, "with_label");
    // `resource_class.new`: users.email defaults to "".
    email.value = Some(view.email.unwrap_or_default().to_owned());
    // Devise validatable's presence validator; browser validations are off.
    email.required_class_only = true;
    email.label = Some(email_label.to_owned());
    email.autofocus = true;
    email.errors = view.email_errors.to_vec();
    email.input_html = vec![("aria-label".to_owned(), AttrValue::str(email_label))];

    let title = t_with(
        view.locale,
        "auth.reset_password",
        &[("domain", view.domain)],
    );

    let body = format!(
        "<h1 class=\"title\">{}</h1>\n{}\n<div class=\"fields-group\">\n{}\n</div>\n\
         <div class=\"actions\">\n{}\n</div>\n",
        escape_once_html(&title),
        view.error_messages,
        simple_form::render(&email),
        simple_form::button("button", t(view.locale, "auth.reset_password"), "submit")
    );

    let form = simple_form::form_for(
        &Form {
            record: Record::Model {
                dom_class: DOM_CLASS,
                persisted_id: None,
            },
            as_name: Some(OBJECT_NAME),
            url: view.url,
            html: Vec::new(),
            authenticity_token: view.authenticity_token,
        },
        &body,
    );

    format!("{form}<div class=\"form-footer\">{}</div>\n", view.links)
}
