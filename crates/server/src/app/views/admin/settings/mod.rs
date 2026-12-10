pub mod about;
pub mod appearance;
pub mod branding;
pub mod content_retention;
pub mod crawlers;
pub mod discovery;
pub mod external;
pub mod links;
pub mod registrations;

pub const OBJECT_NAME: &str = "form_admin_settings";

pub const DOM_CLASS: &str = "form_admin_settings";

use crate::app::views::views_i18n::t;
use crate::vendor::action_view::escape_once_html;
use crate::vendor::simple_form::{self, Input, Kind};

pub fn page_title(locale: &str, key: &str) -> String {
    format!("{}\n", escape_once_html(t(locale, key)))
}

pub fn heading(locale: &str, links: &str) -> String {
    format!(
        "<h1>{}</h1>\n{links}\n",
        escape_once_html(t(locale, "admin.settings.title"))
    )
}

pub fn form(url: &str, authenticity_token: Option<&str>, multipart: bool, body: &str) -> String {
    use crate::vendor::action_view::AttrValue;
    use crate::vendor::simple_form::{Form, Record};

    let html = if multipart {
        vec![
            ("novalidate".to_owned(), AttrValue::Boolean(true)),
            ("enctype".to_owned(), AttrValue::str("multipart/form-data")),
        ]
    } else {
        Vec::new()
    };

    simple_form::form_for(
        &Form {
            record: Record::KeylessModel(DOM_CLASS),
            as_name: None,
            url,
            html,
            authenticity_token,
        },
        body,
    )
}

pub fn actions(locale: &str) -> String {
    format!(
        "<div class=\"actions\">\n{}\n</div>\n",
        simple_form::button("button", t(locale, "generic.save_changes"), "submit")
    )
}

/// `f.input attribute, as: :boolean, wrapper: :with_label`.
pub fn boolean(locale: &str, attribute: &str, checked: bool) -> Input {
    let mut input = Input::new(OBJECT_NAME, attribute, Kind::Boolean, "with_label");
    input.translate_label_and_hint(locale);
    input.checked = checked;
    input
}

/// simple_form's `recommended:` option, translated under `simple_form`.
pub fn recommendation(locale: &str, key: &str) -> (String, String) {
    (
        key.to_owned(),
        simple_form::translate(locale, key)
            .unwrap_or_default()
            .to_owned(),
    )
}

/// `.fields-group` around one input.
pub fn group(body: String) -> String {
    format!("<div class=\"fields-group\">\n{body}\n</div>\n")
}

/// `%h2= t(key)`.
pub fn section_heading(locale: &str, key: &str) -> String {
    format!("<h2>{}</h2>\n", escape_once_html(t(locale, key)))
}

/// `%p.lead= t(key)`.
pub fn lead(locale: &str, key: &str) -> String {
    format!(
        "<p class=\"lead\">{}</p>\n",
        escape_once_html(t(locale, key))
    )
}
