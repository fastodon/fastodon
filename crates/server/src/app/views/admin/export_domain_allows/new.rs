use crate::app::views::admin::export_domain_allows::{DOM_CLASS, OBJECT_NAME};
use crate::app::views::views_i18n::t;
use crate::vendor::action_view::{escape_once_html, AttrValue};
use crate::vendor::simple_form::{self, Form, Input, Kind, Record};

pub struct New<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
}

pub fn page_title(locale: &str, key: &str) -> String {
    format!("{}\n", escape_once_html(t(locale, key)))
}

pub fn render(view: &New<'_>) -> String {
    let mut data = Input::new(OBJECT_NAME, "data", Kind::File, "with_block_label");
    data.label =
        simple_form::translate_from_namespace(view.locale, "labels", &[OBJECT_NAME], None, "data")
            .map(str::to_owned);
    data.hint = simple_form::translate(view.locale, "hints.imports.data").map(str::to_owned);
    // `Admin::Import` validates `:data, presence: true`.
    data.required_class_only = true;

    let body = format!(
        "<div class=\"fields-row\">\n\
         <div class=\"fields-group fields-row__column fields-row__column-6\">\n{}\n</div>\n\
         </div>\n<div class=\"actions\">\n{}\n</div>\n",
        simple_form::render(&data),
        simple_form::button("button", t(view.locale, "imports.upload"), "submit")
    );

    simple_form::form_for(
        &Form {
            record: Record::Model {
                dom_class: DOM_CLASS,
                persisted_id: None,
            },
            as_name: None,
            url: view.url,
            html: vec![
                ("novalidate".to_owned(), AttrValue::Boolean(true)),
                ("enctype".to_owned(), AttrValue::str("multipart/form-data")),
            ],
            authenticity_token: view.authenticity_token,
        },
        &body,
    )
}

pub const TITLE_KEY: &str = "admin.export_domain_allows.new.title";
