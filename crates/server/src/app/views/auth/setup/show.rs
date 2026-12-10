use crate::app::views::auth::shared::progress;
use crate::app::views::views_i18n::{t, t_with, title};
use crate::config::propshaft::Assets;
use crate::vendor::action_view::{escape_once_html, AttrValue};
use crate::vendor::simple_form::{self, Form, Input, Kind, Record};

pub const OBJECT_NAME: &str = "user";
pub const DOM_CLASS: &str = "user";
pub const STAGE: &str = "confirm";

pub struct Show<'a> {
    pub locale: &'a str,
    /// `@user`: the signed-in user, a saved row.
    pub user_id: i64,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub email: &'a str,
    /// `@user.mails_disabled?`: the account awaits approval before any mail.
    pub mails_disabled: bool,
    pub email_errors: &'a [String],
    pub error_messages: &'a str,
    pub approved_registrations: bool,
    pub assets: &'a Assets,
    pub sign_up_tag: &'a str,
}

pub fn page_title(locale: &str, mails_disabled: bool) -> String {
    title(locale, title_key(mails_disabled))
}

fn title_key(mails_disabled: bool) -> &'static str {
    if mails_disabled {
        "auth.setup.title_wait"
    } else {
        "auth.setup.title"
    }
}

pub fn render(view: &Show<'_>) -> String {
    let email_label = simple_form::translate(view.locale, "labels.defaults.email").unwrap_or("");

    let mut email = Input::new(OBJECT_NAME, "email", Kind::Email, "default");
    email.value = Some(view.email.to_owned());
    email.show_label = false;
    email.required = true;
    email.errors = view.email_errors.to_vec();
    email.input_html = vec![
        ("aria-label".to_owned(), AttrValue::str(email_label)),
        ("autocomplete".to_owned(), AttrValue::str("off")),
        ("placeholder".to_owned(), AttrValue::str(email_label)),
    ];

    let (hint, summary, below_hint, button) = if view.mails_disabled {
        (
            "auth.setup.email_settings_hint_wait_html",
            "auth.setup.wrong_email",
            "auth.setup.wrong_email_below_hint_html",
            "auth.setup.correct_email",
        )
    } else {
        (
            "auth.setup.email_settings_hint_html",
            "auth.setup.link_not_received",
            "auth.setup.email_below_hint_html",
            "auth.resend_confirmation",
        )
    };
    let title = escape_once_html(t(view.locale, title_key(view.mails_disabled)));
    let lead = t_with(
        view.locale,
        hint,
        &[(
            "email",
            &format!("<strong>{}</strong>", escape_once_html(view.email)),
        )],
    );

    let body = format!(
        "{}\n<h1 class=\"title\">{title}</h1>\n<p class=\"lead\">{lead}</p>\n{}\n\
         <details>\n<summary class=\"lead\">\n<strong>{}</strong>\n</summary>\n\
         <p class=\"lead\">{}</p>\n<div class=\"fields-group\">\n{}\n</div>\n\
         <div class=\"actions\">\n{}\n</div>\n</details>\n",
        progress::render(view.locale, STAGE, view.approved_registrations, view.assets),
        view.error_messages,
        escape_once_html(t(view.locale, summary)),
        t(view.locale, below_hint),
        simple_form::render(&email),
        simple_form::button_with(
            "button",
            t(view.locale, button),
            "submit",
            Some("button timer-button"),
            true
        )
    );

    let form = simple_form::form_for(
        &Form {
            record: Record::Model {
                dom_class: DOM_CLASS,
                persisted_id: Some(view.user_id),
            },
            as_name: None,
            url: view.url,
            html: Vec::new(),
            authenticity_token: view.authenticity_token,
        },
        &body,
    );

    format!("{}\n{form}", view.sign_up_tag)
}
