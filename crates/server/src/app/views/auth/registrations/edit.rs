use crate::app::views::views_i18n::{t, t_with, title};
use crate::vendor::action_view::{escape_once_html, AttrValue};
use crate::vendor::simple_form::{self, Form, Input, Kind, Record};

pub const OBJECT_NAME: &str = "user";
pub const DOM_CLASS: &str = "user";
pub const FORM_CLASS: &str = "auth_edit";

pub struct Edit<'a> {
    pub locale: &'a str,
    /// `resource`: the signed-in user, a saved row.
    pub user_id: i64,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub domain: &'a str,
    pub self_destruct: bool,
    pub status: &'a str,
    pub sessions: &'a str,
    pub error_messages: &'a str,
    pub email: Option<&'a str>,
    pub suspended: bool,
    pub seamless_external_login: bool,
    pub has_encrypted_password: bool,
    pub omniauth_only: bool,
    pub sso_account_settings: Option<&'a str>,
    pub migration_link: &'a str,
    pub aliases_link: &'a str,
    pub delete_link: &'a str,
    pub errors: &'a Errors<'a>,
}

#[derive(Default)]
pub struct Errors<'a> {
    pub email: &'a [String],
    pub current_password: &'a [String],
    pub password: &'a [String],
    pub password_confirmation: &'a [String],
}

pub fn page_title(locale: &str) -> String {
    title(locale, "settings.account_settings")
}

fn column(inner: String) -> String {
    format!(
        "<div class=\"fields-row__column fields-group fields-row__column-6\">\n{inner}\n</div>\n"
    )
}

fn labelled(
    locale: &str,
    attribute: &str,
    label_key: &str,
    kind: Kind,
    required: bool,
    disabled: bool,
    errors: &[String],
) -> Input {
    let label = simple_form::translate(locale, label_key).unwrap_or("");
    let mut input = Input::new(OBJECT_NAME, attribute, kind, "with_label");
    input.label = Some(label.to_owned());
    input.required = required;
    input.disabled = disabled;
    input.errors = errors.to_vec();
    input.input_html = vec![("aria-label".to_owned(), AttrValue::str(label))];
    input
}

pub fn render(view: &Edit<'_>) -> String {
    let mut out = String::new();

    if view.self_destruct {
        out.push_str(&format!(
            "<div class=\"flash-message warning\">\n{}\n</div>\n",
            escape_once_html(&t_with(
                view.locale,
                "auth.status.self_destruct",
                &[("domain", view.domain)]
            ))
        ));
    } else {
        out.push_str(&format!("{}\n", view.status));
    }

    out.push_str(&format!(
        "<h2 class=\"heading-medium\">{}</h2>\n",
        escape_once_html(t(view.locale, "auth.security"))
    ));

    let show_password_form =
        (!view.seamless_external_login || view.has_encrypted_password) && !view.omniauth_only;

    let body = if show_password_form {
        let mut email = labelled(
            view.locale,
            "email",
            "labels.defaults.email",
            Kind::Email,
            true,
            view.suspended,
            view.errors.email,
        );
        email.value = view.email.map(str::to_owned);
        email.hint = simple_form::translate(view.locale, "hints.defaults.email").map(str::to_owned);

        let mut current_password = labelled(
            view.locale,
            "current_password",
            "labels.defaults.current_password",
            Kind::Password,
            true,
            view.suspended,
            view.errors.current_password,
        );
        current_password.input_html.push((
            "autocomplete".to_owned(),
            AttrValue::str("current-password"),
        ));

        let mut password = labelled(
            view.locale,
            "password",
            "labels.defaults.new_password",
            Kind::Password,
            false,
            view.suspended,
            view.errors.password,
        );
        password.hint =
            simple_form::translate(view.locale, "hints.defaults.password").map(str::to_owned);
        password.input_html.extend([
            ("autocomplete".to_owned(), AttrValue::str("new-password")),
            ("minlength".to_owned(), AttrValue::str("8")),
            ("maxlength".to_owned(), AttrValue::str("72")),
        ]);

        let mut confirmation = labelled(
            view.locale,
            "password_confirmation",
            "labels.defaults.confirm_new_password",
            Kind::Password,
            false,
            view.suspended,
            view.errors.password_confirmation,
        );
        confirmation
            .input_html
            .push(("autocomplete".to_owned(), AttrValue::str("new-password")));

        format!(
            "<div class=\"fields-row\">\n{}{}</div>\n<div class=\"fields-row\">\n{}{}</div>\n\
             <div class=\"actions\">\n{}\n</div>\n",
            column(simple_form::render(&email)),
            column(simple_form::render(&current_password)),
            column(simple_form::render(&password)),
            column(simple_form::render(&confirmation)),
            simple_form::button_with(
                "button",
                t(view.locale, "generic.save_changes"),
                "submit",
                Some("button"),
                view.suspended
            )
        )
    } else if view.omniauth_only && view.sso_account_settings.is_some() {
        format!(
            "{}\n",
            crate::vendor::action_view::link_to(
                Some(&crate::vendor::action_view::Content::text(t(
                    view.locale,
                    "users.go_to_sso_account_settings"
                ))),
                view.sso_account_settings.unwrap_or_default(),
                &[],
            )
        )
    } else {
        format!(
            "<p class=\"hint\">{}</p>\n",
            escape_once_html(t(view.locale, "users.seamless_external_login"))
        )
    };

    out.push_str(&simple_form::form_for(
        &Form {
            record: Record::Model {
                dom_class: DOM_CLASS,
                persisted_id: Some(view.user_id),
            },
            as_name: Some(OBJECT_NAME),
            url: view.url,
            html: vec![
                ("class".to_owned(), AttrValue::str(FORM_CLASS)),
                ("method".to_owned(), AttrValue::str("put")),
                ("novalidate".to_owned(), AttrValue::Boolean(false)),
            ],
            authenticity_token: view.authenticity_token,
        },
        &format!("{}\n{body}", view.error_messages),
    ));

    out.push_str(&format!("<hr class=\"spacer\">\n{}\n", view.sessions));

    if !view.suspended && !view.self_destruct {
        let section = |heading: &str, link: &str| {
            format!(
                "<hr class=\"spacer\">\n<h2 class=\"heading-medium\">{}</h2>\n<p class=\"muted-hint\">{link}</p>\n",
                escape_once_html(t(view.locale, heading))
            )
        };
        out.push_str(&section("auth.migrate_account", view.migration_link));
        out.push_str(&section(
            "migrations.incoming_migrations",
            view.aliases_link,
        ));
        out.push_str(&section("auth.delete_account", view.delete_link));
    }

    out
}
