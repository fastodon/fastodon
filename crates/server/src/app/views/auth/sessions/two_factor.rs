use crate::app::views::views_i18n::{t, t_with, title};
use crate::vendor::action_view::{escape_once_html, AttrValue};
use crate::vendor::ruby_string::is_blank;
use crate::vendor::simple_form::{self, Form, Input, Kind, Record};

pub const OBJECT_NAME: &str = "user";
pub const OTP_FORM_ID: &str = "otp-authentication-form";
pub const WEBAUTHN_FORM_ID: &str = "webauthn-form";

pub struct TwoFactor<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub webauthn_enabled: bool,
    pub scheme_type: &'a str,
    pub site_contact_email: Option<&'a str>,
    pub two_factor_tag: &'a str,
}

pub fn page_title(locale: &str) -> String {
    title(locale, "auth.login")
}

fn form(url: &str, authenticity_token: Option<&str>, id: &str, hidden: bool, body: &str) -> String {
    let class = if hidden { "hidden" } else { "" };
    simple_form::form_for(
        &Form {
            record: Record::Model {
                dom_class: OBJECT_NAME,
                persisted_id: None,
            },
            as_name: Some(OBJECT_NAME),
            url,
            html: vec![
                ("class".to_owned(), AttrValue::str(class)),
                ("id".to_owned(), AttrValue::str(id)),
                ("method".to_owned(), AttrValue::str("post")),
            ],
            authenticity_token,
        },
        body,
    )
}

fn otp_form(view: &TwoFactor<'_>, hidden: bool) -> String {
    let label = simple_form::translate(view.locale, "labels.defaults.otp_attempt").unwrap_or("");
    let mut otp = Input::new(OBJECT_NAME, "otp_attempt", Kind::String, "with_label");
    otp.label = Some(label.to_owned());
    otp.autofocus = true;
    otp.input_html = vec![
        ("aria-label".to_owned(), AttrValue::str(label)),
        ("autocomplete".to_owned(), AttrValue::str("one-time-code")),
    ];

    let mut body = format!(
        "<p class=\"hint authentication-hint\">{}</p>\n<div class=\"fields-group\">\n{}\n</div>\n\
         <div class=\"actions\">\n{}\n</div>\n",
        escape_once_html(simple_form::translate(view.locale, "hints.sessions.otp").unwrap_or("")),
        simple_form::render(&otp),
        simple_form::button("button", t(view.locale, "auth.login"), "submit")
    );

    if let Some(email) = view.site_contact_email.filter(|value| !is_blank(value)) {
        let link = crate::vendor::action_view::link_to(
            Some(&crate::vendor::action_view::Content::text(email)),
            &format!("mailto:{email}"),
            &[],
        );
        body.push_str(&format!(
            "<p class=\"hint subtle-hint\">{}</p>\n",
            t_with(view.locale, "users.otp_lost_help_html", &[("email", &link)])
        ));
    }

    if view.webauthn_enabled {
        body.push_str(&format!(
            "<div class=\"form-footer\">\n{}\n</div>\n",
            crate::vendor::action_view::link_to(
                Some(&crate::vendor::action_view::Content::text(t(
                    view.locale,
                    "auth.link_to_webauth"
                ))),
                "#",
                &[("id".to_owned(), AttrValue::str("link-to-webauthn"))],
            )
        ));
    }

    form(
        view.url,
        view.authenticity_token,
        OTP_FORM_ID,
        hidden,
        &body,
    )
}

fn webauthn_form(view: &TwoFactor<'_>, hidden: bool) -> String {
    let body = format!(
        "<h3 class=\"title\">{}</h3>\n<p class=\"hint\">{}</p>\n<div class=\"actions\">\n{}\n</div>\n\
         <div class=\"form-footer\">\n<p>{}</p>\n{}\n</div>\n",
        escape_once_html(
            simple_form::translate(view.locale, "title.sessions.webauthn").unwrap_or("")
        ),
        escape_once_html(
            simple_form::translate(view.locale, "hints.sessions.webauthn").unwrap_or("")
        ),
        simple_form::button_with(
            "button",
            t(view.locale, "auth.use_security_key"),
            "submit",
            Some("js-webauthn"),
            false
        ),
        escape_once_html(t(view.locale, "auth.dont_have_your_security_key")),
        crate::vendor::action_view::link_to(
            Some(&crate::vendor::action_view::Content::text(t(
                view.locale,
                "auth.link_to_otp"
            ))),
            "#",
            &[("id".to_owned(), AttrValue::str("link-to-otp"))],
        )
    );

    format!(
        "<p class=\"flash-message hidden\" id=\"unsupported-browser-message\">{}</p>\n\
         <p class=\"flash-message alert hidden\" id=\"security-key-error-message\">{}</p>\n{}",
        escape_once_html(t(view.locale, "webauthn_credentials.not_supported")),
        escape_once_html(t(view.locale, "webauthn_credentials.invalid_credential")),
        form(
            view.url,
            view.authenticity_token,
            WEBAUTHN_FORM_ID,
            hidden,
            &body
        )
    )
}

pub fn render(view: &TwoFactor<'_>) -> String {
    let mut out = format!("{}\n", view.two_factor_tag);
    if view.webauthn_enabled {
        out.push_str(&webauthn_form(view, view.scheme_type != "webauthn"));
        out.push('\n');
    }
    out.push_str(&otp_form(view, view.scheme_type != "totp"));
    out.push('\n');
    out
}
