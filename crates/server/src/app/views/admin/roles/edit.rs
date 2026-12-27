use crate::app::views::admin::roles::form::{self, Fields};
use crate::app::views::admin::roles::DOM_CLASS;
use crate::app::views::views_i18n::{t, t_with};
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};
use crate::vendor::simple_form::{self, Form, Record};

pub struct Edit<'a> {
    pub id: i64,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub fields: &'a Fields<'a>,
}

pub fn page_title(locale: &str, everyone: bool, name: &str) -> String {
    let display = if everyone {
        t(locale, "admin.roles.everyone").to_owned()
    } else {
        name.to_owned()
    };
    format!(
        "{}\n",
        escape_once_html(&t_with(locale, "admin.roles.edit", &[("name", &display)]))
    )
}

pub fn heading_actions(locale: &str, can_destroy: bool, path: &str) -> String {
    if !can_destroy {
        return String::new();
    }
    format!(
        "{}\n",
        action_view::link_to(
            Some(&Content::text(t(locale, "admin.roles.delete"))),
            path,
            &[
                (
                    "data-confirm".to_owned(),
                    AttrValue::str(t(locale, "admin.accounts.are_you_sure")),
                ),
                (
                    "class".to_owned(),
                    AttrValue::str("button button--destructive"),
                ),
                ("rel".to_owned(), AttrValue::str("nofollow")),
                ("data-method".to_owned(), AttrValue::str("delete")),
            ],
        )
    )
}

pub fn render(view: &Edit<'_>) -> String {
    let body = format!(
        "{}\n{}",
        form::render(view.fields),
        crate::vendor::simple_form::actions(view.fields.locale, "generic.save_changes")
    );

    simple_form::form_for(
        &Form {
            record: Record::Model {
                dom_class: DOM_CLASS,
                persisted_id: Some(view.id),
            },
            as_name: None,
            url: view.url,
            html: Vec::new(),
            authenticity_token: view.authenticity_token,
        },
        &body,
    )
}
