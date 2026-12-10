//! `auth/sessions/sign_in_token`: the code mailed to a user signing in after a long inactivity.

use crate::app::views::views_i18n::{t, t_with, title};
use crate::vendor::action_view::{escape_once_html, AttrValue, Content};
use crate::vendor::ruby_string::is_blank;
use crate::vendor::simple_form::{self, Form, Input, Kind, Record};

pub const OBJECT_NAME: &str = "user";

/// The button whose name asks for a new code.
pub const RESEND_PARAM: &str = "sign_in_token_resend";

pub struct SignInToken<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
    /// The user being signed in, the form's (persisted) resource.
    pub user_id: i64,
    pub site_contact_email: Option<&'a str>,
}

pub fn page_title(locale: &str) -> String {
    title(locale, "auth.login")
}

pub fn render(view: &SignInToken<'_>) -> String {
    let label = simple_form::translate(view.locale, "labels.defaults.sign_in_token_attempt")
        .unwrap_or_default();
    let mut attempt = Input::new(
        OBJECT_NAME,
        "sign_in_token_attempt",
        Kind::String,
        "with_label",
    );
    attempt.label = Some(label.to_owned());
    attempt.required = true;
    attempt.autofocus = true;
    attempt.input_html = vec![
        ("aria-label".to_owned(), AttrValue::str(label)),
        ("autocomplete".to_owned(), AttrValue::str("off")),
    ];

    let mut body = format!(
        "<h1 class=\"title\">{}</h1>\n<p class=\"lead\">{}</p>\n<div class=\"fields-group\">\n{}\n</div>\n\
         <div class=\"actions\">\n{}\n{}\n</div>\n",
        escape_once_html(t(view.locale, "users.inactive_sign_in_title")),
        escape_once_html(t(view.locale, "users.inactive_sign_in_confirmation")),
        simple_form::render(&attempt),
        simple_form::button_with(
            RESEND_PARAM,
            simple_form::translate(view.locale, "labels.defaults.sign_in_token_resend")
                .unwrap_or_default(),
            "submit",
            Some("secondary"),
            false,
        ),
        simple_form::button("button", t(view.locale, "auth.login"), "submit"),
    );

    if let Some(email) = view.site_contact_email.filter(|value| !is_blank(value)) {
        let link = crate::vendor::action_view::link_to(
            Some(&Content::text(email)),
            &format!("mailto:{email}"),
            &[],
        );
        body.push_str(&format!(
            "<p class=\"hint subtle-hint\">{}</p>\n",
            t_with(
                view.locale,
                "users.generic_access_help_html",
                &[("email", &link)]
            )
        ));
    }

    // Haml ends the template at the form, which closes on its last silent `- if`: no newline.
    simple_form::form_for(
        &Form {
            record: Record::Model {
                dom_class: OBJECT_NAME,
                persisted_id: Some(view.user_id),
            },
            as_name: Some(OBJECT_NAME),
            url: view.url,
            html: vec![("method".to_owned(), AttrValue::str("post"))],
            authenticity_token: view.authenticity_token,
        },
        &body,
    )
}
