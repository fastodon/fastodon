use crate::app::views::admin::relays::{DOM_CLASS, OBJECT_NAME};
use crate::app::views::views_i18n::{t, title};
use crate::vendor::action_view::escape_once_html;
use crate::vendor::simple_form::{self, Form, Input, Kind, Record};

pub const DIRECTIONS: [&str; 2] = ["bidirectional", "broadcast"];

pub struct New<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub acct: Option<&'a str>,
    pub acct_errors: &'a [String],
    pub direction: &'a str,
    pub requires_opt_in: bool,
    pub error_messages: &'a str,
}

pub fn page_title(locale: &str) -> String {
    title(locale, "admin.relays.add_new")
}

fn translation(locale: &str, namespace: &str, attribute: &str) -> Option<String> {
    simple_form::translate_from_namespace(locale, namespace, &[OBJECT_NAME], None, attribute)
        .map(str::to_owned)
}

/// `Admin::RelaysHelper#relays_direction_label`.
fn direction_label(locale: &str, direction: &str) -> String {
    let label = simple_form::translate(locale, &format!("labels.relay.directions.{direction}"))
        .unwrap_or_default();
    let hint = simple_form::translate(locale, &format!("hints.relay.directions.{direction}"))
        .unwrap_or_default();
    format!(
        "{}<span class=\"hint\">{}</span>",
        escape_once_html(label),
        escape_once_html(hint)
    )
}

pub fn render(view: &New<'_>) -> String {
    let mut acct = Input::new(OBJECT_NAME, "acct", Kind::String, "with_block_label");
    acct.label = translation(view.locale, "labels", "acct");
    acct.hint = translation(view.locale, "hints", "acct");
    acct.value = view.acct.map(str::to_owned);
    acct.errors = view.acct_errors.to_vec();

    let mut direction = Input::new(
        OBJECT_NAME,
        "direction",
        Kind::RadioButtons,
        "with_block_label",
    );
    direction.label = translation(view.locale, "labels", "direction");
    direction.hint = translation(view.locale, "hints", "direction");
    direction.collection = DIRECTIONS
        .iter()
        .map(|value| (direction_label(view.locale, value), (*value).to_owned()))
        .collect();
    direction.collection_html_labels = true;
    direction.selected = vec![view.direction.to_owned()];

    let mut requires_opt_in =
        Input::new(OBJECT_NAME, "requires_opt_in", Kind::Boolean, "with_label");
    requires_opt_in.label = translation(view.locale, "labels", "requires_opt_in");
    requires_opt_in.hint = translation(view.locale, "hints", "requires_opt_in");
    requires_opt_in.checked = view.requires_opt_in;

    let body = format!(
        "{}\n<div class=\"fields-group\">\n{}\n</div>\n<div class=\"fields-group\">\n{}\n</div>\n\
         <div class=\"fields-group\">\n{}\n</div>\n<div class=\"actions\">\n{}\n</div>\n",
        view.error_messages,
        simple_form::render(&acct),
        simple_form::render(&direction),
        simple_form::render(&requires_opt_in),
        simple_form::button(
            "button",
            t(view.locale, "admin.relays.save_and_enable"),
            "submit"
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
            html: Vec::new(),
            authenticity_token: view.authenticity_token,
        },
        &body,
    )
}
