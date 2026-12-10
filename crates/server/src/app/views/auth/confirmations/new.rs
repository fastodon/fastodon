use crate::app::views::auth::shared::progress;
use crate::app::views::views_i18n::{t, t_with, title};
use crate::config::propshaft::Assets;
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
    pub signed_in: bool,
    pub already_confirmed: Option<&'a AlreadyConfirmed<'a>>,
    pub approved_registrations: bool,
    pub assets: &'a Assets,
    pub links: &'a str,
}

pub struct AlreadyConfirmed<'a> {
    pub approved: bool,
    pub username: &'a str,
    pub app_redirect: Option<(&'a str, &'a str)>,
    pub login_link: &'a str,
}

pub fn page_title(locale: &str) -> String {
    title(locale, "auth.resend_confirmation")
}

fn confirmed(view: &New<'_>, state: &AlreadyConfirmed<'_>) -> String {
    let stage = if state.approved {
        "completed"
    } else {
        "confirmed"
    };
    let body = if state.approved {
        let tail = match state.app_redirect {
            Some((app_name, link)) => format!(
                "<p class=\"lead\">{}</p>\n",
                t_with(
                    view.locale,
                    "auth.confirmations.redirect_to_app_html",
                    &[
                        ("app_name", &escape_once_html(app_name)),
                        ("clicking_this_link", link)
                    ]
                )
            ),
            None => format!(
                "<p class=\"lead\">{}</p>\n",
                t_with(
                    view.locale,
                    "auth.confirmations.proceed_to_login_html",
                    &[("login_link", state.login_link)]
                )
            ),
        };
        format!(
            "<h1 class=\"title\">{}</h1>\n<p class=\"lead\">{}</p>\n{tail}",
            escape_once_html(&t_with(
                view.locale,
                "auth.confirmations.welcome_title",
                &[("name", state.username)]
            )),
            escape_once_html(&t_with(
                view.locale,
                "auth.confirmations.registration_complete",
                &[("domain", view.domain)]
            ))
        )
    } else {
        format!(
            "<h1 class=\"title\">{}</h1>\n<p class=\"lead\">{}</p>\n",
            escape_once_html(t(view.locale, "auth.confirmations.awaiting_review_title")),
            escape_once_html(&t_with(
                view.locale,
                "auth.confirmations.awaiting_review",
                &[("domain", view.domain)]
            ))
        )
    };

    format!(
        "<div class=\"simple_form\">\n{}\n{body}</div>\n",
        progress::render(view.locale, stage, view.approved_registrations, view.assets)
    )
}

pub fn render(view: &New<'_>) -> String {
    let body = match view.already_confirmed {
        Some(state) => confirmed(view, state),
        None => {
            let label = simple_form::translate(view.locale, "labels.defaults.email").unwrap_or("");
            let mut email = Input::new(OBJECT_NAME, "email", Kind::Email, "with_label");
            email.label = Some(label.to_owned());
            email.value = Some(view.email.unwrap_or_default().to_owned());
            // Devise validatable's presence validator; browser validations are off.
            email.required_class_only = true;
            email.autofocus = true;
            email.readonly = view.signed_in;
            email.errors = view.email_errors.to_vec();
            email.input_html = vec![("aria-label".to_owned(), AttrValue::str(label))];
            if view.signed_in {
                email.hint = Some(escape_once_html(t(
                    view.locale,
                    "auth.confirmations.wrong_email_hint",
                )));
            }

            let form_body = format!(
                "<h1 class=\"title\">{}</h1>\n{}\n<div class=\"fields-group\">\n{}\n</div>\n\
                 <div class=\"actions\">\n{}\n</div>\n",
                escape_once_html(&t_with(
                    view.locale,
                    "auth.resend_confirmation",
                    &[("domain", view.domain)]
                )),
                view.error_messages,
                simple_form::render(&email),
                simple_form::button(
                    "button",
                    t(view.locale, "auth.resend_confirmation"),
                    "submit"
                )
            );

            simple_form::form_for(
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
                &form_body,
            )
        }
    };

    format!("{body}<div class=\"form-footer\">{}</div>\n", view.links)
}
