use crate::app::views::admin::webhooks::form::{self, Fields};
use crate::app::views::admin::webhooks::DOM_CLASS;
use crate::app::views::views_i18n::title;
use crate::vendor::simple_form::{self, Form, Record};

pub const TITLE_KEY: &str = "admin.webhooks.edit";

pub struct Edit<'a> {
    pub id: i64,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub fields: &'a Fields<'a>,
}

pub fn page_title(locale: &str) -> String {
    title(locale, TITLE_KEY)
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
