use crate::app::views::views_i18n::{t, title};
use crate::vendor::action_view::{self, escape_once_html, AttrValue};
use crate::vendor::simple_form::{self, Form, Input, Kind, Record};

pub const OBJECT_NAME: &str = "new_webauthn_credential";

pub struct New<'a> {
    pub locale: &'a str,
    pub action_path: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub script_tag: &'a str,
}

pub fn page_title(locale: &str) -> String {
    title(locale, "settings.webauthn_authentication")
}

pub fn render(view: &New<'_>) -> String {
    let mut nickname = Input::new(OBJECT_NAME, "nickname", Kind::String, "with_block_label");
    nickname.label = Some(t(view.locale, "webauthn_credentials.nickname").to_owned());
    nickname.hint = Some(t(view.locale, "webauthn_credentials.nickname_hint").to_owned());
    nickname.required = true;
    nickname.input_html = vec![
        ("autocomplete".to_owned(), AttrValue::str("off")),
        ("name".to_owned(), AttrValue::str("nickname")),
    ];
    let body = format!(
        "<p class=\"flash-message hidden\" id=\"unsupported-browser-message\">{}</p>\n<p class=\"flash-message alert hidden\" id=\"security-key-error-message\">{}</p>\n<p class=\"hint\">{}</p>\n{}\n<div class=\"fields_group\">\n{}\n</div>\n<div class=\"actions\">\n{}\n</div>\n",
        escape_once_html(t(view.locale, "webauthn_credentials.not_supported")),
        escape_once_html(t(view.locale, "webauthn_credentials.invalid_credential")),
        t(view.locale, "webauthn_credentials.description_html"),
        // The script fills it with the credential's JSON.
        action_view::hidden_field_tag("credential", None),
        simple_form::render(&nickname),
        simple_form::button_with(
            "button",
            t(view.locale, "webauthn_credentials.add"),
            "submit",
            Some("js-webauthn"),
            true,
        )
    );
    format!(
        "{}{}\n",
        simple_form::form_for(
            &Form {
                record: Record::Scope(OBJECT_NAME),
                as_name: Some(OBJECT_NAME),
                url: view.action_path,
                html: vec![
                    ("id".to_owned(), AttrValue::str(OBJECT_NAME)),
                    ("method".to_owned(), AttrValue::str("post")),
                ],
                authenticity_token: view.authenticity_token,
            },
            &body,
        ),
        view.script_tag
    )
}
