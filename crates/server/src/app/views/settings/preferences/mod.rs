pub mod appearance;
pub mod notifications;
pub mod other;
pub mod posting_defaults;

use crate::app::views::views_i18n::t;
use crate::vendor::action_view::{self, AttrValue, Content};
use crate::vendor::simple_form::{self, Form, Record};

pub const OBJECT_NAME: &str = "user";

pub const SETTINGS_OBJECT_NAME: &str = "user[settings_attributes]";

pub const DOM_CLASS: &str = "user";

pub fn heading_actions(locale: &str, form_id: &str) -> String {
    format!(
        "{}\n",
        action_view::button_tag(
            &Content::text(t(locale, "generic.save_changes")),
            &[
                ("class".to_owned(), AttrValue::str("button")),
                ("form".to_owned(), AttrValue::str(form_id)),
            ],
        )
    )
}

pub fn form(url: &str, form_id: &str, authenticity_token: Option<&str>, body: &str) -> String {
    simple_form::form_for(
        &Form {
            record: Record::Model {
                dom_class: DOM_CLASS,
                persisted_id: Some(0),
            },
            as_name: None,
            url,
            html: vec![("id".to_owned(), AttrValue::str(form_id))],
            authenticity_token,
        },
        body,
    )
}

pub fn recommendation(locale: &str) -> (String, String) {
    (
        "recommended".to_owned(),
        simple_form::translate(locale, "recommended")
            .unwrap_or_default()
            .to_owned(),
    )
}

pub fn hint(locale: &str, key: &str) -> Option<String> {
    simple_form::translate(locale, key).map(action_view::escape_once_html)
}

pub fn boolean(
    attribute: &str,
    label: &str,
    hint: Option<String>,
    checked: bool,
) -> simple_form::Input {
    let mut input = simple_form::Input::new(
        SETTINGS_OBJECT_NAME,
        attribute,
        simple_form::Kind::Boolean,
        "with_label",
    );
    input.label = Some(label.to_owned());
    input.hint = hint;
    input.checked = checked;
    input
}
