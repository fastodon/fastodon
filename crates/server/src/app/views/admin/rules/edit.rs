use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::admin::rules::DOM_CLASS;
use crate::app::views::views_i18n::{t, title};
use crate::config::propshaft::Assets;
use crate::vendor::action_view::escape_once_html;
use crate::vendor::simple_form::{self, Form, Record};

pub struct Edit<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub persisted_id: i64,
    pub error_messages: &'a str,
    pub fields: &'a str,
    pub translation_rows: &'a [String],
    pub add_translation_link: &'a str,
}

pub fn page_title(locale: &str) -> String {
    title(locale, "admin.rules.edit")
}

pub fn add_translation_link(locale: &str, assets: &Assets, template: &str) -> String {
    format!(
        "<a class=\"table-action-link add_fields\" \
         data-association-insertion-node=\".keywords-table tbody\" \
         data-association-insertion-method=\"append\" \
         data-association=\"translation\" data-associations=\"translations\" \
         data-association-insertion-template=\"{}\" href=\"#\">{}{}\n</a>",
        escape_once_html(template),
        material_symbol(assets, "add"),
        escape_once_html(t(locale, "admin.rules.add_translation"))
    )
}

pub fn render(view: &Edit<'_>) -> String {
    let rows: String = view
        .translation_rows
        .iter()
        .map(|row| format!("{row}\n"))
        .collect();

    let body = format!(
        "{}\n{}\n<hr class=\"spacer\">\n<h2>{}</h2>\n<p class=\"hint\">{}</p>\n\
         <div class=\"table-wrapper\">\n<table class=\"table keywords-table\">\n\
         <thead>\n<tr>\n<th>{}</th>\n<th></th>\n</tr>\n</thead>\n\
         <tbody>\n{rows}</tbody>\n<tfoot>\n<tr>\n<td colspan=\"3\">\n{}</td>\n</tr>\n</tfoot>\n\
         </table>\n</div>\n<div class=\"actions\">\n{}\n</div>\n",
        view.error_messages,
        view.fields,
        escape_once_html(t(view.locale, "admin.rules.translations")),
        escape_once_html(t(view.locale, "admin.rules.translations_explanation")),
        escape_once_html(t(view.locale, "admin.rules.translation")),
        view.add_translation_link,
        simple_form::button("button", t(view.locale, "generic.save_changes"), "submit")
    );

    simple_form::form_for(
        &Form {
            record: Record::Model {
                dom_class: DOM_CLASS,
                persisted_id: Some(view.persisted_id),
            },
            as_name: None,
            url: view.url,
            html: Vec::new(),
            authenticity_token: view.authenticity_token,
        },
        &body,
    )
}
