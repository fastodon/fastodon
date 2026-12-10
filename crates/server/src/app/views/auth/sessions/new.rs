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
    /// `resource_class.new(sign_in_params)`: what a failed sign-in submitted, or "".
    pub email: &'a str,
    pub omniauth_only: bool,
    pub omniauthable: bool,
    pub provider_links: &'a [String],
    pub seamless_external_login: bool,
    pub within_authorization_flow: bool,
    pub links: &'a str,
}

pub fn page_title(locale: &str) -> String {
    title(locale, "auth.login")
}

fn labelled(locale: &str, attribute: &str, label_key: &str, kind: Kind, autofocus: bool) -> Input {
    let label = simple_form::translate(locale, label_key).unwrap_or("");
    let mut input = Input::new(OBJECT_NAME, attribute, kind, "with_label");
    input.label = Some(label.to_owned());
    input.required = true;
    input.autofocus = autofocus;
    input.input_html = vec![("aria-label".to_owned(), AttrValue::str(label))];
    input
}

pub fn render(view: &New<'_>) -> String {
    let mut out = String::new();

    if !view.omniauth_only {
        let email_key = if view.seamless_external_login {
            "labels.defaults.username_or_email"
        } else {
            "labels.defaults.email"
        };
        let mut email = labelled(view.locale, "email", email_key, Kind::Email, true);
        email.value = Some(view.email.to_owned());

        let mut password = labelled(
            view.locale,
            "password",
            "labels.defaults.password",
            Kind::Password,
            false,
        );
        password.input_html.push((
            "autocomplete".to_owned(),
            AttrValue::str("current-password"),
        ));

        let title = t_with(
            view.locale,
            "auth.sign_in.title",
            &[("domain", view.domain)],
        );
        let preamble = t_with(
            view.locale,
            "auth.sign_in.preamble_html",
            &[("domain", &escape_once_html(view.domain))],
        );

        let body = format!(
            "<h1 class=\"title\">{}</h1>\n<p class=\"lead\">{preamble}</p>\n\
             <div class=\"fields-group\">\n{}\n</div>\n<div class=\"fields-group\">\n{}\n</div>\n\
             <div class=\"actions\">\n{}\n</div>\n",
            escape_once_html(&title),
            simple_form::render(&email),
            simple_form::render(&password),
            simple_form::button("button", t(view.locale, "auth.login"), "submit")
        );

        out.push_str(&simple_form::form_for(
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
        ));
    }

    if view.omniauthable && !view.provider_links.is_empty() {
        let heading = if view.omniauth_only {
            format!(
                "<h1>{}</h1>\n",
                escape_once_html(t(view.locale, "auth.log_in_with"))
            )
        } else {
            format!(
                "<h2>{}</h2>\n",
                escape_once_html(t(view.locale, "auth.or_log_in_with"))
            )
        };
        let providers: String = view
            .provider_links
            .iter()
            .map(|link| format!("{link}\n"))
            .collect();
        out.push_str(&format!(
            "<div class=\"simple_form alternative-login\">\n{heading}<div class=\"actions\">\n{providers}</div>\n</div>\n"
        ));
    }

    if !view.within_authorization_flow {
        out.push_str(&format!(
            "<div class=\"form-footer\">{}</div>\n",
            view.links
        ));
    }

    out
}
