use crate::app::views::admin::settings::{actions, form, OBJECT_NAME};
use crate::app::views::views_i18n::t;
use crate::vendor::action_view::{escape_once_html, AttrValue};
use crate::vendor::simple_form::{self, Input, Kind};

pub const TITLE_KEY: &str = "admin.settings.content_retention.title";

pub struct Show<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub media_cache_retention_period: &'a str,
    pub backups_retention_period: &'a str,
    pub content_cache_retention_period: &'a str,
    pub error_messages: &'a str,
    pub errors: &'a dyn Fn(&str) -> Vec<String>,
}

fn period(locale: &str, attribute: &str, value: &str, errors: Vec<String>) -> Input {
    let mut input = Input::new(OBJECT_NAME, attribute, Kind::Integer, "with_block_label");
    input.translate_label_and_hint(locale);
    input.value = Some(value.to_owned());
    input.errors = errors;
    input.input_html = vec![("pattern".to_owned(), AttrValue::str("[0-9]+"))];
    input
}

pub fn render(view: &Show<'_>) -> String {
    let media = period(
        view.locale,
        "media_cache_retention_period",
        view.media_cache_retention_period,
        (view.errors)("media_cache_retention_period"),
    );
    let backups = period(
        view.locale,
        "backups_retention_period",
        view.backups_retention_period,
        (view.errors)("backups_retention_period"),
    );
    let mut content = period(
        view.locale,
        "content_cache_retention_period",
        view.content_cache_retention_period,
        (view.errors)("content_cache_retention_period"),
    );
    content.hint = None;
    content.warning_hint = simple_form::translate(
        view.locale,
        "hints.form_admin_settings.content_cache_retention_period",
    )
    .map(escape_once_html);

    let body = format!(
        "{}\n<p class=\"lead\">{}</p>\n<div class=\"fields-group\">\n{}\n{}\n</div>\n\
         <h2>{}</h2>\n<div class=\"fields-group\">\n{}\n</div>\n{}",
        view.error_messages,
        escape_once_html(t(view.locale, "admin.settings.content_retention.preamble")),
        simple_form::render(&media),
        simple_form::render(&backups),
        escape_once_html(t(
            view.locale,
            "admin.settings.content_retention.danger_zone"
        )),
        simple_form::render(&content),
        actions(view.locale)
    );

    form(view.url, view.authenticity_token, false, &body)
}
