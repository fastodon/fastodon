use crate::app::views::admin::domain_allows::{DOM_CLASS, OBJECT_NAME};
use crate::app::views::views_i18n::{t, title};
use crate::vendor::simple_form::{self, Form, Input, Kind, Record};

pub struct New<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub domain: Option<&'a str>,
    pub domain_errors: &'a [String],
    pub error_messages: &'a str,
}

pub fn page_title(locale: &str) -> String {
    title(locale, "admin.domain_allows.add_new")
}

pub fn render(view: &New<'_>) -> String {
    let mut domain = Input::new(OBJECT_NAME, "domain", Kind::String, "with_label");
    domain.label = Some(t(view.locale, "admin.domain_blocks.domain").to_owned());
    domain.hint =
        simple_form::translate_from_namespace(view.locale, "hints", &[OBJECT_NAME], None, "domain")
            .map(str::to_owned);
    domain.required = true;
    // `domain_allows.domain` defaults to "".
    domain.value = Some(view.domain.unwrap_or_default().to_owned());
    domain.errors = view.domain_errors.to_vec();

    let body = format!(
        "{}\n<div class=\"fields-group\">\n{}\n</div>\n<div class=\"actions\">\n{}\n</div>\n",
        view.error_messages,
        simple_form::render(&domain),
        simple_form::button(
            "button",
            t(view.locale, "admin.domain_allows.add_new"),
            "submit"
        )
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
