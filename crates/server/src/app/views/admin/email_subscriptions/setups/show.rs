use crate::app::views::views_i18n::t;
use crate::vendor::action_view::escape_once_html;
use crate::vendor::simple_form::{self, Form, Input, Kind, Record};

pub const OBJECT_NAME: &str = "form_email_subscriptions_confirmation";

pub const DOM_CLASS: &str = "form_email_subscriptions_confirmation";

pub const LIST_KEYS: [&str; 4] = [
    "admin.email_subscriptions.setups.show.list.1_permission_explanation",
    "admin.email_subscriptions.setups.show.list.2_feature_explanation",
    "admin.email_subscriptions.setups.show.list.3_privacy_policy_warning",
    "admin.email_subscriptions.setups.show.list.4_cost_warning",
];

pub struct Show<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub error_messages: &'a str,
    pub agreement_email_volume: bool,
    pub agreement_privacy_and_terms: bool,
}

pub fn page_title(locale: &str) -> String {
    super::super::page_title(locale)
}

pub fn heading(locale: &str) -> String {
    super::super::heading(locale)
}

fn agreement(locale: &str, attribute: &str, checked: bool) -> Input {
    let mut input = Input::new(OBJECT_NAME, attribute, Kind::Boolean, "with_label");
    input.label = simple_form::translate_from_namespace(
        locale,
        "labels",
        &["form_email_subscriptions_confirmation"],
        None,
        attribute,
    )
    .map(str::to_owned);
    input.checked = checked;
    input
}

pub fn render(view: &Show<'_>) -> String {
    let items: String = LIST_KEYS
        .iter()
        .map(|key| format!("<li>{}</li>\n", escape_once_html(t(view.locale, key))))
        .collect();

    let body = format!(
        "{}\n<h3>{}</h3>\n<ol class=\"numbered-list\">\n{items}</ol>\n\
         <div class=\"fields-group\">\n{}\n{}\n</div>\n<div class=\"actions\">\n{}\n</div>\n",
        view.error_messages,
        escape_once_html(t(
            view.locale,
            "admin.email_subscriptions.setups.show.important_information"
        )),
        simple_form::render(&agreement(
            view.locale,
            "agreement_email_volume",
            view.agreement_email_volume
        )),
        simple_form::render(&agreement(
            view.locale,
            "agreement_privacy_and_terms",
            view.agreement_privacy_and_terms
        )),
        simple_form::button(
            "button",
            t(
                view.locale,
                "admin.email_subscriptions.setups.show.enable_feature"
            ),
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
