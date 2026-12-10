use crate::app::views::admin::settings::{actions, form, OBJECT_NAME};
use crate::app::views::views_i18n::t;
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};
use crate::vendor::simple_form::{self, Input, Kind};

pub const TITLE_KEY: &str = "admin.settings.about.title";

pub const DOMAIN_BLOCK_AUDIENCES: [&str; 3] = ["disabled", "users", "all"];

pub struct Show<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub site_extended_description: &'a str,
    pub show_domain_blocks: &'a str,
    pub show_domain_blocks_rationale: &'a str,
    pub status_page_url: &'a str,
    pub site_terms: &'a str,
    pub status_page_placeholder: &'a str,
    pub admin_rules_path: &'a str,
    pub error_messages: &'a str,
    pub errors: &'a dyn Fn(&str) -> Vec<String>,
}

fn audience(locale: &str, attribute: &str, value: &str, errors: Vec<String>) -> Input {
    let mut input = Input::new(OBJECT_NAME, attribute, Kind::Select, "with_label");
    input.translate_label_and_hint(locale);
    input.collection = DOMAIN_BLOCK_AUDIENCES
        .iter()
        .map(|item| {
            (
                t(locale, &format!("admin.settings.domain_blocks.{item}")).to_owned(),
                (*item).to_owned(),
            )
        })
        .collect();
    input.collection_wrapper_tag = Some("ul".to_owned());
    input.item_wrapper_tag = Some("li".to_owned());
    input.value = Some(value.to_owned());
    input.errors = errors;
    input
}

pub fn render(view: &Show<'_>) -> String {
    let mut description = Input::new(
        OBJECT_NAME,
        "site_extended_description",
        Kind::Text,
        "with_block_label",
    );
    description.translate_label_and_hint(view.locale);
    description.value = Some(view.site_extended_description.to_owned());
    description.errors = (view.errors)("site_extended_description");
    description.input_html = vec![("rows".to_owned(), AttrValue::str("8"))];

    let mut status_page = Input::new(
        OBJECT_NAME,
        "status_page_url",
        Kind::Url,
        "with_block_label",
    );
    status_page.translate_label_and_hint(view.locale);
    status_page.value = Some(view.status_page_url.to_owned());
    status_page.errors = (view.errors)("status_page_url");
    status_page.input_html = vec![(
        "placeholder".to_owned(),
        AttrValue::str(view.status_page_placeholder),
    )];

    let mut terms = Input::new(OBJECT_NAME, "site_terms", Kind::Text, "with_block_label");
    terms.translate_label_and_hint(view.locale);
    terms.value = Some(view.site_terms.to_owned());
    terms.errors = (view.errors)("site_terms");
    terms.input_html = vec![("rows".to_owned(), AttrValue::str("8"))];

    let rules_link = action_view::link_to(
        Some(&Content::text(t(
            view.locale,
            "admin.settings.about.manage_rules",
        ))),
        view.admin_rules_path,
        &[],
    );

    let body = format!(
        "{}\n<p class=\"lead\">{}</p>\n<div class=\"fields-group\">\n{}\n\
         <p class=\"hint\">\n{}\n{rules_link}\n</p>\n</div>\n\
         <div class=\"fields-row\">\n\
         <div class=\"fields-row__column fields-row__column-6 fields-group\">\n{}\n</div>\n\
         <div class=\"fields-row__column fields-row__column-6 fields-group\">\n{}\n</div>\n</div>\n\
         <div class=\"fields-group\">\n{}\n</div>\n\
         <div class=\"fields-group\">\n{}\n</div>\n{}",
        view.error_messages,
        escape_once_html(t(view.locale, "admin.settings.about.preamble")),
        simple_form::render(&description),
        escape_once_html(t(view.locale, "admin.settings.about.rules_hint")),
        simple_form::render(&audience(
            view.locale,
            "show_domain_blocks",
            view.show_domain_blocks,
            (view.errors)("show_domain_blocks")
        )),
        simple_form::render(&audience(
            view.locale,
            "show_domain_blocks_rationale",
            view.show_domain_blocks_rationale,
            (view.errors)("show_domain_blocks_rationale")
        )),
        simple_form::render(&status_page),
        simple_form::render(&terms),
        actions(view.locale)
    );

    form(view.url, view.authenticity_token, false, &body)
}
