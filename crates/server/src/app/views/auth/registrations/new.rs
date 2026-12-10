use crate::app::views::auth::shared::progress;
use crate::app::views::views_i18n::{t, t_with, title};
use crate::config::propshaft::Assets;
use crate::vendor::action_view::{escape_once_html, AttrValue};
use crate::vendor::simple_form::{self, Form, Input, Kind, Record};

pub const OBJECT_NAME: &str = "user";
pub const DOM_CLASS: &str = "user";
pub const STAGE: &str = "details";
pub const USERNAME_LENGTH_LIMIT: usize = 30;
pub const PASSWORD_MIN_LENGTH: usize = 8;
pub const PASSWORD_MAX_LENGTH: usize = 72;
pub const INVITE_TEXT_SIZE_LIMIT: usize = 420;

pub struct New<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub domain: &'a str,
    pub error_messages: &'a str,
    pub invited_by_card: Option<&'a str>,
    pub min_age: Option<i64>,
    pub date_of_birth_input: Option<&'a str>,
    pub approved_registrations: bool,
    pub invite_bypasses_approval: bool,
    pub require_invite_text: bool,
    pub accept_param: Option<&'a str>,
    pub terms_agreement_label: &'a str,
    pub submit_label: &'a str,
    pub assets: &'a Assets,
    pub errors: &'a Errors<'a>,
    pub values: &'a Values<'a>,
}

#[derive(Default)]
pub struct Values<'a> {
    pub username: Option<&'a str>,
    pub email: Option<&'a str>,
    pub website: Option<&'a str>,
    pub invite_request_text: Option<&'a str>,
    pub invite_code: Option<&'a str>,
}

#[derive(Default)]
pub struct Errors<'a> {
    pub username: &'a [String],
    pub email: &'a [String],
    pub password: &'a [String],
    pub password_confirmation: &'a [String],
    pub invite_request_text: &'a [String],
}

pub fn page_title(locale: &str) -> String {
    title(locale, "auth.register")
}

fn honeypot(locale: &str, label: &str) -> String {
    simple_form::translate(locale, "labels.defaults.honeypot")
        .unwrap_or("")
        .replace("%{label}", label)
}

fn label_of(locale: &str, key: &str) -> String {
    simple_form::translate(locale, key).unwrap_or("").to_owned()
}

fn hint_of(locale: &str, key: &str) -> Option<String> {
    simple_form::translate(locale, key).map(str::to_owned)
}

pub fn render(view: &New<'_>) -> String {
    let mut username = Input::new(
        &simple_form::nested_object_name(OBJECT_NAME, "account_attributes"),
        "username",
        Kind::String,
        "with_label",
    );
    username.label = Some(label_of(view.locale, "labels.defaults.username"));
    username.hint = hint_of(view.locale, "hints.defaults.username");
    username.required = true;
    username.append = Some(format!("@{}", view.domain));
    username.errors = view.errors.username.to_vec();
    username.wrapper_id_class = Some(format!("{OBJECT_NAME}_account_username"));
    // `build_resource`: accounts.username defaults to "".
    username.value = Some(view.values.username.unwrap_or_default().to_owned());
    username.input_html = vec![
        ("autocomplete".to_owned(), AttrValue::str("off")),
        ("pattern".to_owned(), AttrValue::str("[a-zA-Z0-9_]+")),
        (
            "maxlength".to_owned(),
            AttrValue::Str(USERNAME_LENGTH_LIMIT.to_string()),
        ),
    ];

    let mut email = Input::new(OBJECT_NAME, "email", Kind::Email, "with_label");
    email.label = Some(label_of(view.locale, "labels.defaults.email"));
    email.required = true;
    email.errors = view.errors.email.to_vec();
    // users.email defaults to "".
    email.value = Some(view.values.email.unwrap_or_default().to_owned());
    email.input_html = vec![("autocomplete".to_owned(), AttrValue::str("username"))];

    let mut password = Input::new(OBJECT_NAME, "password", Kind::Password, "with_label");
    password.label = Some(label_of(view.locale, "labels.defaults.password"));
    password.required = true;
    password.errors = view.errors.password.to_vec();
    password.input_html = vec![
        ("autocomplete".to_owned(), AttrValue::str("new-password")),
        (
            "minlength".to_owned(),
            AttrValue::Str(PASSWORD_MIN_LENGTH.to_string()),
        ),
        (
            "maxlength".to_owned(),
            AttrValue::Str(PASSWORD_MAX_LENGTH.to_string()),
        ),
    ];

    let confirm_label = label_of(view.locale, "labels.defaults.confirm_password");
    let mut confirmation = Input::new(
        OBJECT_NAME,
        "password_confirmation",
        Kind::Password,
        "default",
    );
    confirmation.show_label = false;
    confirmation.required = true;
    confirmation.placeholder = Some(confirm_label.clone());
    confirmation.errors = view.errors.password_confirmation.to_vec();
    confirmation.input_html = vec![
        ("aria-label".to_owned(), AttrValue::str(&confirm_label)),
        ("autocomplete".to_owned(), AttrValue::str("new-password")),
        (
            "maxlength".to_owned(),
            AttrValue::Str(PASSWORD_MAX_LENGTH.to_string()),
        ),
    ];

    let password_label = label_of(view.locale, "labels.defaults.password");
    let password_honeypot = honeypot(view.locale, &password_label);
    let mut confirm_password = Input::new(OBJECT_NAME, "confirm_password", Kind::String, "default");
    confirm_password.show_label = false;
    confirm_password.placeholder = Some(password_honeypot.clone());
    confirm_password.input_html = vec![
        ("aria-label".to_owned(), AttrValue::str(&password_honeypot)),
        ("autocomplete".to_owned(), AttrValue::str("off")),
    ];

    let website_honeypot = honeypot(view.locale, "Website");
    let mut website = Input::new(OBJECT_NAME, "website", Kind::Url, "with_label");
    website.label = Some(website_honeypot.clone());
    website.value = view.values.website.map(str::to_owned);
    website.input_html = vec![
        ("aria-label".to_owned(), AttrValue::str(&website_honeypot)),
        ("autocomplete".to_owned(), AttrValue::str("off")),
    ];

    let mut invite_code = Input::new(OBJECT_NAME, "invite_code", Kind::Hidden, "default");
    invite_code.show_label = false;
    invite_code.value = view.values.invite_code.map(str::to_owned);

    let mut agreement = Input::new(OBJECT_NAME, "agreement", Kind::Boolean, "with_label");
    agreement.label = Some(view.terms_agreement_label.to_owned());
    agreement.show_label = true;

    let invited = view
        .invited_by_card
        .map(|card| {
            format!(
                "<div class=\"fields-group invited-by\">\n<p class=\"hint\">{}</p>\n{card}\n</div>\n",
                escape_once_html(t(view.locale, "invites.invited_by"))
            )
        })
        .unwrap_or_default();

    let date_of_birth = match (view.min_age, view.date_of_birth_input) {
        (Some(_), Some(rendered)) => {
            format!("<div class=\"fields-group\">\n{rendered}\n</div>\n")
        }
        _ => String::new(),
    };

    let invite_request = if view.approved_registrations && !view.invite_bypasses_approval {
        let mut text = Input::new(
            &simple_form::nested_object_name(OBJECT_NAME, "invite_request_attributes"),
            "text",
            Kind::Text,
            "with_block_label",
        );
        text.label = Some(label_of(view.locale, "labels.invite_request.text"));
        text.hint = Some(escape_once_html(&t_with(
            view.locale,
            "auth.sign_up.manual_review",
            &[("domain", view.domain)],
        )));
        text.required = view.require_invite_text;
        text.errors = view.errors.invite_request_text.to_vec();
        text.wrapper_id_class = Some(format!("{OBJECT_NAME}_invite_request_text"));
        text.value = view.values.invite_request_text.map(str::to_owned);
        text.input_html = vec![(
            "maxlength".to_owned(),
            AttrValue::Str(INVITE_TEXT_SIZE_LIMIT.to_string()),
        )];
        format!(
            "<div class=\"fields-group\">\n{}\n</div>\n",
            simple_form::render(&text)
        )
    } else {
        String::new()
    };

    let mut accept = vec![
        ("type".to_owned(), AttrValue::str("hidden")),
        ("name".to_owned(), AttrValue::str("accept")),
        ("id".to_owned(), AttrValue::str("accept")),
    ];
    if let Some(value) = view.accept_param {
        accept.push(("value".to_owned(), AttrValue::str(value)));
    }

    let body = format!(
        "{}\n<h1 class=\"title\">{}</h1>\n<p class=\"lead\">{}</p>\n{}\n{invited}\
         <div class=\"fields-group\">\n{}\n{}\n{}\n{}\n{}\n{}\n</div>\n{date_of_birth}{invite_request}\
         {}\n{}\n<div class=\"fields-group\">\n{}\n</div>\n<div class=\"actions\">\n{}\n</div>\n",
        progress::render(
            view.locale,
            STAGE,
            view.approved_registrations,
            view.assets
        ),
        escape_once_html(&t_with(view.locale, "auth.sign_up.title", &[("domain", view.domain)])),
        escape_once_html(t(view.locale, "auth.sign_up.preamble")),
        view.error_messages,
        simple_form::render(&username),
        simple_form::render(&email),
        simple_form::render(&password),
        simple_form::render(&confirmation),
        simple_form::render(&confirm_password),
        simple_form::render(&website),
        crate::vendor::action_view::self_closing("input", &accept),
        simple_form::render(&invite_code),
        simple_form::render(&agreement),
        simple_form::button("button", view.submit_label, "submit")
    );

    simple_form::form_for(
        &Form {
            record: Record::Model {
                dom_class: DOM_CLASS,
                persisted_id: None,
            },
            as_name: Some(OBJECT_NAME),
            url: view.url,
            html: vec![("novalidate".to_owned(), AttrValue::Boolean(false))],
            authenticity_token: view.authenticity_token,
        },
        &body,
    )
}
