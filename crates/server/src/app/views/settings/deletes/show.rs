use crate::app::views::views_i18n::{t, t_with};
use crate::vendor::action_view::{escape_once_html, AttrValue};
use crate::vendor::simple_form::{self, Form, Input, Kind, Record};

pub const DOM_CLASS: &str = "form_delete_confirmation";

pub const OBJECT_NAME: &str = "form_delete_confirmation";

pub struct Show<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub warn: bool,
    pub with_password: bool,
    pub username: &'a str,
    pub edit_registration_path: &'a str,
    pub new_confirmation_path: &'a str,
    pub site_contact_email: &'a str,
    pub privacy_policy_path: &'a str,
}

pub fn page_title(locale: &str, acct: &str) -> String {
    format!(
        "{}\n",
        escape_once_html(&t_with(locale, "deletes.title", &[("acct", acct)]))
    )
}

pub fn render(view: &Show<'_>) -> String {
    let warnings: String = if view.warn {
        [
            "deletes.warning.irreversible",
            "deletes.warning.username_unavailable",
            "deletes.warning.data_removal",
            "deletes.warning.caches",
        ]
        .iter()
        .map(|key| {
            format!(
                "<li class=\"warning-hint\">{}</li>\n",
                escape_once_html(t(view.locale, key))
            )
        })
        .collect()
    } else {
        [
            t_with(
                view.locale,
                "deletes.warning.email_change_html",
                &[("path", view.edit_registration_path)],
            ),
            t_with(
                view.locale,
                "deletes.warning.email_reconfirmation_html",
                &[("path", view.new_confirmation_path)],
            ),
            t_with(
                view.locale,
                "deletes.warning.email_contact_html",
                &[("email", view.site_contact_email)],
            ),
            escape_once_html(t(view.locale, "deletes.warning.username_available")),
        ]
        .iter()
        .map(|value| format!("<li class=\"positive-hint\">{value}</li>\n"))
        .collect()
    };

    let mut username = Input::new(OBJECT_NAME, "username", Kind::String, "with_block_label");
    username.label = Some(t(view.locale, "deletes.confirm_username").to_owned());
    username.hint = Some(t_with(
        view.locale,
        "deletes.confirm_username_hint_html",
        &[("username", view.username)],
    ));
    username.input_html = vec![("autocomplete".to_owned(), AttrValue::str("off"))];
    let mut field = simple_form::render(&username);
    if view.with_password {
        let mut password = Input::new(OBJECT_NAME, "password", Kind::Password, "with_block_label");
        password.label = simple_form::translate_from_namespace(
            view.locale,
            "labels",
            &["form_delete_confirmation"],
            None,
            "password",
        )
        .map(str::to_owned);
        password.hint = Some(escape_once_html(t(view.locale, "deletes.confirm_password")));
        password.input_html = vec![(
            "autocomplete".to_owned(),
            AttrValue::str("current-password"),
        )];
        field.push('\n');
        field.push_str(&simple_form::render(&password));
    }

    let body = format!(
        "<p class=\"hint\">{}</p>\n<ul class=\"hint\">\n{warnings}</ul>\n\
         <p class=\"hint\">{}</p>\n<hr class=\"spacer\">\n{field}\n\
         <div class=\"actions\">\n{}\n</div>\n",
        escape_once_html(t(view.locale, "deletes.warning.before")),
        t_with(
            view.locale,
            "deletes.warning.more_details_html",
            &[("terms_path", view.privacy_policy_path)],
        ),
        simple_form::button_with(
            "button",
            t(view.locale, "deletes.proceed"),
            "submit",
            Some("negative"),
            false,
        ),
    );

    simple_form::form_for(
        &Form {
            record: Record::Model {
                dom_class: DOM_CLASS,
                persisted_id: None,
            },
            as_name: None,
            url: view.url,
            html: vec![("method".to_owned(), AttrValue::str("delete"))],
            authenticity_token: view.authenticity_token,
        },
        &body,
    )
}
