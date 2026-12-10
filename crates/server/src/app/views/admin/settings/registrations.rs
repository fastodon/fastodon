use crate::app::views::admin::settings::{actions, form, OBJECT_NAME};
use crate::app::views::views_i18n::t;
use crate::vendor::action_view::{escape_once_html, AttrValue};
use crate::vendor::simple_form::{self, Input, Kind};

pub const TITLE_KEY: &str = "admin.settings.registrations.title";

pub const REGISTRATION_MODES: [&str; 3] = ["open", "approved", "none"];

pub struct Show<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub min_age: &'a str,
    pub registrations_mode: &'a str,
    pub require_invite_text: bool,
    pub postpone_confirmation_emails: bool,
    pub approved_registrations: bool,
    pub captcha_available: bool,
    pub captcha_enabled: bool,
    pub closed_registrations_message: &'a str,
    pub error_messages: &'a str,
    pub errors: &'a dyn Fn(&str) -> Vec<String>,
}

pub fn render(view: &Show<'_>) -> String {
    let mut min_age = Input::new(OBJECT_NAME, "min_age", Kind::String, "with_block_label");
    min_age.translate_label_and_hint(view.locale);
    min_age.value = Some(view.min_age.to_owned());
    min_age.errors = (view.errors)("min_age");
    min_age.input_html = vec![("inputmode".to_owned(), AttrValue::str("numeric"))];

    let mut mode = Input::new(
        OBJECT_NAME,
        "registrations_mode",
        Kind::Select,
        "with_label",
    );
    mode.translate_label_and_hint(view.locale);
    mode.collection = REGISTRATION_MODES
        .iter()
        .map(|item| {
            (
                t(
                    view.locale,
                    &format!("admin.settings.registrations_mode.modes.{item}"),
                )
                .to_owned(),
                (*item).to_owned(),
            )
        })
        .collect();
    mode.warning_hint = Some(escape_once_html(t(
        view.locale,
        "admin.settings.registrations_mode.warning_hint",
    )));
    mode.value = Some(view.registrations_mode.to_owned());
    mode.errors = (view.errors)("registrations_mode");

    let mut invite_text = Input::new(
        OBJECT_NAME,
        "require_invite_text",
        Kind::Boolean,
        "with_label",
    );
    invite_text.translate_label_and_hint(view.locale);
    invite_text.checked = view.require_invite_text;
    invite_text.disabled = !view.approved_registrations;

    let mut postpone = Input::new(
        OBJECT_NAME,
        "postpone_confirmation_emails",
        Kind::Boolean,
        "with_label",
    );
    postpone.translate_label_and_hint(view.locale);
    postpone.checked = view.postpone_confirmation_emails;

    let captcha = if view.captcha_available {
        let mut input = Input::new(OBJECT_NAME, "captcha_enabled", Kind::Boolean, "with_label");
        input.label = Some(t(view.locale, "admin.settings.captcha_enabled.title").to_owned());
        input.hint = Some(t(view.locale, "admin.settings.captcha_enabled.desc_html").to_owned());
        input.checked = view.captcha_enabled;
        format!(
            "<div class=\"fields-group\">\n{}\n</div>\n",
            simple_form::render(&input)
        )
    } else {
        String::new()
    };

    let mut closed = Input::new(
        OBJECT_NAME,
        "closed_registrations_message",
        Kind::Text,
        "with_block_label",
    );
    closed.translate_label_and_hint(view.locale);
    closed.value = Some(view.closed_registrations_message.to_owned());
    closed.errors = (view.errors)("closed_registrations_message");
    closed.input_html = vec![("rows".to_owned(), AttrValue::str("8"))];

    let body = format!(
        "{}\n<p class=\"lead\">{}</p>\n<div class=\"flash-message\">{}</div>\n\
         <div class=\"fields-group\">\n{}\n</div>\n\
         <div class=\"fields-row\">\n\
         <div class=\"fields-row__column fields-row__column-6 fields-group\">\n{}\n</div>\n\
         <div class=\"fields-row__column fields-row__column-6 fields-group\">\n{}\n</div>\n</div>\n\
         <div class=\"fields-group\">\n{}\n</div>\n\
         {captcha}<div class=\"fields-group\">\n{}\n</div>\n{}",
        view.error_messages,
        escape_once_html(t(view.locale, "admin.settings.registrations.preamble")),
        escape_once_html(t(
            view.locale,
            "admin.settings.registrations.moderation_recommandation"
        )),
        simple_form::render(&min_age),
        simple_form::render(&mode),
        simple_form::render(&invite_text),
        simple_form::render(&postpone),
        simple_form::render(&closed),
        actions(view.locale)
    );

    form(view.url, view.authenticity_token, false, &body)
}
