use crate::app::views::settings::applications::form::{self, Form as FormFields, DOM_CLASS};
use crate::app::views::views_i18n::{t, t_with};
use crate::vendor::action_view::escape_once_html;
use crate::vendor::simple_form::{self, Form, Record};

pub struct Show<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub application_id: i64,
    pub authenticity_token: Option<&'a str>,
    pub uid: &'a str,
    pub secret: &'a str,
    pub token: &'a str,
    pub regenerate_link: &'a str,
    pub fields: &'a FormFields<'a>,
}

pub fn page_title(locale: &str, name: &str) -> String {
    format!(
        "{}\n",
        escape_once_html(&t_with(
            locale,
            "doorkeeper.applications.show.title",
            &[("name", name)],
        ))
    )
}

fn row(label: &str, value: &str) -> String {
    format!(
        "<tr>\n<th>{}</th>\n<td>\n<code>{}</code>\n</td>\n</tr>\n",
        escape_once_html(label),
        escape_once_html(value)
    )
}

pub fn render(view: &Show<'_>) -> String {
    let body = format!(
        "{}\n<div class=\"actions\">\n{}\n</div>\n",
        form::render(view.fields),
        simple_form::button("button", t(view.locale, "generic.save_changes"), "submit"),
    );

    let form = simple_form::form_for(
        &Form {
            record: Record::Model {
                dom_class: DOM_CLASS,
                persisted_id: Some(view.application_id),
            },
            as_name: None,
            url: view.url,
            html: Vec::new(),
            authenticity_token: view.authenticity_token,
        },
        &body,
    );

    format!(
        "<p class=\"hint\">{}</p>\n<div class=\"table-wrapper\">\n<table class=\"table\">\n\
         <tbody>\n{}{}{}<tr>\n<th></th>\n<td>{}</td>\n</tr>\n</tbody>\n</table>\n</div>\n\
         <hr>\n{form}",
        escape_once_html(t(view.locale, "applications.warning")),
        row(
            t(view.locale, "doorkeeper.applications.show.application_id"),
            view.uid
        ),
        row(
            t(view.locale, "doorkeeper.applications.show.secret"),
            view.secret
        ),
        row(t(view.locale, "applications.your_token"), view.token),
        view.regenerate_link,
    )
}
