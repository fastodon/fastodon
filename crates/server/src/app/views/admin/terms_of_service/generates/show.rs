use crate::app::views::views_i18n::{t, title};
use crate::vendor::action_view::escape_once_html;
use crate::vendor::simple_form::{self, Form, Input, Kind, Record};

pub const OBJECT_NAME: &str = "terms_of_service_generator";

pub const DOM_CLASS: &str = "terms_of_service_generator";

pub const VARIABLES: [&str; 9] = [
    "domain",
    "min_age",
    "jurisdiction",
    "choice_of_law",
    "admin_email",
    "dmca_email",
    "dmca_address",
    "arbitration_address",
    "arbitration_website",
];

pub struct Show<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub error_messages: &'a str,
    pub values: &'a [(String, Option<String>)],
}

pub fn page_title(locale: &str) -> String {
    title(locale, "admin.terms_of_service.generates.title")
}

pub fn render(view: &Show<'_>) -> String {
    let groups: String = VARIABLES
        .iter()
        .map(|attribute| {
            let kind = if attribute.ends_with("_email") {
                Kind::Email
            } else {
                Kind::String
            };
            let mut input = Input::new(OBJECT_NAME, attribute, kind, "with_label");
            // `validates(*VARIABLES, presence: true)`
            input.required_class_only = true;
            input.label = simple_form::translate_from_namespace(
                view.locale,
                "labels",
                &["terms_of_service_generator"],
                None,
                attribute,
            )
            .map(str::to_owned);
            input.hint = simple_form::translate_from_namespace(
                view.locale,
                "hints",
                &["terms_of_service_generator"],
                None,
                attribute,
            )
            .map(escape_once_html);
            input.value = view
                .values
                .iter()
                .find(|(key, _)| key == attribute)
                .and_then(|(_, value)| value.clone());
            format!(
                "<div class=\"fields-group\">\n{}\n</div>\n",
                simple_form::render(&input)
            )
        })
        .collect();

    let body = format!(
        "{}\n{groups}<div class=\"actions\">\n{}\n</div>\n",
        view.error_messages,
        simple_form::button(
            "button",
            t(view.locale, "admin.terms_of_service.generates.action"),
            "submit"
        ),
    );

    let form = simple_form::form_for(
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
    );

    format!(
        "<p class=\"lead\">{}</p>\n<p class=\"lead\">{}</p>\n<hr class=\"spacer\">\n{form}",
        t(
            view.locale,
            "admin.terms_of_service.generates.explanation_html"
        ),
        t(
            view.locale,
            "admin.terms_of_service.generates.chance_to_review_html"
        ),
    )
}
