use crate::app::views::views_i18n::{t, title};
use crate::vendor::action_view::{escape_once_html, AttrValue};
use crate::vendor::simple_form::{self, Form, Input, Kind, Record};

pub const OBJECT_NAME: &str = "user";
pub const DOM_CLASS: &str = "user";

pub const PASSWORD_MIN_LENGTH: usize = 8;
pub const PASSWORD_MAX_LENGTH: usize = 72;

pub struct Edit<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub reset_password_token: Option<&'a str>,
    pub password_errors: &'a [String],
    pub password_confirmation_errors: &'a [String],
    pub error_messages: &'a str,
    pub seamless_external_login: bool,
    pub has_encrypted_password: bool,
    pub links: &'a str,
}

pub fn page_title(locale: &str) -> String {
    title(locale, "auth.set_new_password")
}

fn password_input(
    locale: &str,
    attribute: &str,
    label_key: &str,
    autofocus: bool,
    extra: Vec<(String, AttrValue)>,
    errors: &[String],
) -> Input {
    let label = simple_form::translate(locale, label_key).unwrap_or("");
    let mut input = Input::new(OBJECT_NAME, attribute, Kind::Password, "with_label");
    input.label = Some(label.to_owned());
    input.required = true;
    input.autofocus = autofocus;
    input.errors = errors.to_vec();
    input.hint =
        simple_form::translate_from_namespace(locale, "hints", &[OBJECT_NAME], None, attribute)
            .map(str::to_owned);
    let mut html = vec![("aria-label".to_owned(), AttrValue::str(label))];
    html.extend(extra);
    input.input_html = html;
    input
}

pub fn render(view: &Edit<'_>) -> String {
    let body = if !view.seamless_external_login || view.has_encrypted_password {
        let mut token = Input::new(OBJECT_NAME, "reset_password_token", Kind::Hidden, "default");
        token.value = view.reset_password_token.map(str::to_owned);
        token.show_label = false;

        let password = password_input(
            view.locale,
            "password",
            "labels.defaults.new_password",
            true,
            vec![
                ("autocomplete".to_owned(), AttrValue::str("new-password")),
                (
                    "minlength".to_owned(),
                    AttrValue::Str(PASSWORD_MIN_LENGTH.to_string()),
                ),
                (
                    "maxlength".to_owned(),
                    AttrValue::Str(PASSWORD_MAX_LENGTH.to_string()),
                ),
            ],
            view.password_errors,
        );

        let confirmation = password_input(
            view.locale,
            "password_confirmation",
            "labels.defaults.confirm_new_password",
            false,
            vec![("autocomplete".to_owned(), AttrValue::str("new-password"))],
            view.password_confirmation_errors,
        );

        format!(
            "{}\n<div class=\"fields-group\">\n{}\n</div>\n<div class=\"fields-group\">\n{}\n</div>\n\
             <div class=\"actions\">\n{}\n</div>\n",
            simple_form::render(&token),
            simple_form::render(&password),
            simple_form::render(&confirmation),
            simple_form::button("button", t(view.locale, "auth.set_new_password"), "submit")
        )
    } else {
        format!(
            "<p class=\"hint\">{}</p>\n",
            escape_once_html(t(view.locale, "users.seamless_external_login"))
        )
    };

    let form = simple_form::form_for(
        &Form {
            record: Record::Model {
                dom_class: DOM_CLASS,
                persisted_id: None,
            },
            as_name: Some(OBJECT_NAME),
            url: view.url,
            html: vec![
                ("method".to_owned(), AttrValue::str("put")),
                ("novalidate".to_owned(), AttrValue::Boolean(false)),
            ],
            authenticity_token: view.authenticity_token,
        },
        &format!("{}\n{body}", view.error_messages),
    );

    format!("{form}<div class=\"form-footer\">{}</div>\n", view.links)
}
