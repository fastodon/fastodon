use crate::app::views::views_i18n::{t, t_with};
use crate::vendor::action_view::escape_once_html;
use crate::vendor::simple_form::{self, Form, Input, Kind, Record};

pub const OBJECT_NAME: &str = "user";

pub const DOM_CLASS: &str = "user";

pub const DISABLE_WITH: &str = "Update User";

pub struct Show<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub user_id: i64,
    pub email: &'a str,
    pub unconfirmed_email: Option<&'a str>,
    pub unconfirmed_email_errors: &'a [String],
}

pub fn page_title(locale: &str, username: &str) -> String {
    format!(
        "{}\n",
        escape_once_html(&t_with(
            locale,
            "admin.accounts.change_email.title",
            &[("username", username)],
        ))
    )
}

pub fn render(view: &Show<'_>) -> String {
    let mut email = Input::new(OBJECT_NAME, "email", Kind::Email, "with_label");
    email.label = Some(t(view.locale, "admin.accounts.change_email.current_email").to_owned());
    email.disabled = true;
    // `validates :email, presence: true`
    email.required_class_only = true;
    email.value = Some(view.email.to_owned());

    let mut unconfirmed = Input::new(OBJECT_NAME, "unconfirmed_email", Kind::Email, "with_label");
    unconfirmed.label = Some(t(view.locale, "admin.accounts.change_email.new_email").to_owned());
    unconfirmed.value = view.unconfirmed_email.map(str::to_owned);
    unconfirmed.errors = view.unconfirmed_email_errors.to_vec();

    let body = format!(
        "<div class=\"fields-group\">\n{}\n</div>\n<div class=\"fields-group\">\n{}\n</div>\n\
         <div class=\"actions\">\n{}\n</div>\n",
        simple_form::render(&email),
        simple_form::render(&unconfirmed),
        simple_form::submit_with(
            t(view.locale, "admin.accounts.change_email.submit"),
            Some("button"),
            DISABLE_WITH
        )
    );

    simple_form::form_for(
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
    )
}
