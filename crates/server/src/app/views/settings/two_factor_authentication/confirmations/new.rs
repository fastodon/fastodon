use crate::app::views::views_i18n::{t, title};
use crate::vendor::action_view::{escape_once_html, AttrValue};
use crate::vendor::simple_form::{self, Form, Input, Kind, Record};

pub const OBJECT_NAME: &str = "form_two_factor_confirmation";

pub struct New<'a> {
    pub locale: &'a str,
    pub secret: &'a str,
    pub qrcode: &'a str,
    pub oauth: Option<&'a str>,
    pub action_path: &'a str,
    pub authenticity_token: Option<&'a str>,
}

pub fn page_title(locale: &str) -> String {
    title(locale, "settings.two_factor_authentication")
}

pub fn render(view: &New<'_>) -> String {
    let label = simple_form::translate(view.locale, "labels.defaults.otp_attempt").unwrap_or("");
    let hint = t(view.locale, "otp_authentication.code_hint");
    let mut otp = Input::new(OBJECT_NAME, "otp_attempt", Kind::String, "with_label");
    otp.label = Some(label.to_owned());
    otp.hint = Some(hint.to_owned());
    otp.required = true;
    otp.input_html = vec![("autocomplete".to_owned(), AttrValue::str("off"))];
    let oauth = match view.oauth {
        Some(value) => format!(
            "<input type=\"hidden\" name=\"oauth\" id=\"oauth\" value=\"{}\" />",
            escape_once_html(value)
        ),
        None => "<input type=\"hidden\" name=\"oauth\" id=\"oauth\" />".to_owned(),
    };
    let grouped_secret = view
        .secret
        .as_bytes()
        .chunks(4)
        .map(|chunk| String::from_utf8_lossy(chunk))
        .collect::<Vec<_>>()
        .join(" ");
    let body = format!(
        "<p class=\"hint\">{}</p>\n<div class=\"qr-wrapper\">\n<div class=\"qr-code\">{}</div>\n<div class=\"qr-alternative\">\n<p class=\"hint\">{}</p>\n<samp class=\"qr-alternative__code\">{}</samp>\n</div>\n</div>\n<div class=\"fields-group\">\n{oauth}\n{}\n</div>\n<div class=\"actions\">\n{}\n</div>\n",
        t(view.locale, "otp_authentication.instructions_html"),
        view.qrcode,
        escape_once_html(t(view.locale, "otp_authentication.manual_instructions")),
        escape_once_html(&grouped_secret),
        simple_form::render(&otp),
        simple_form::button(
            "button",
            t(view.locale, "otp_authentication.enable"),
            "submit"
        )
    );
    simple_form::form_for(
        &Form {
            record: Record::Model {
                dom_class: OBJECT_NAME,
                persisted_id: None,
            },
            as_name: Some(OBJECT_NAME),
            url: view.action_path,
            html: vec![("method".to_owned(), AttrValue::str("post"))],
            authenticity_token: view.authenticity_token,
        },
        &body,
    )
}
