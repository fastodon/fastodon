use crate::app::views::admin::custom_emojis::{DOM_CLASS, IMAGE_MIME_TYPES, OBJECT_NAME};
use crate::app::views::views_i18n::{t, t_with, title};
use crate::vendor::action_view::{escape_once_html, AttrValue};
use crate::vendor::simple_form::{self, Form, Input, Kind, Record};

pub const TITLE_KEY: &str = "admin.custom_emojis.new.title";

pub struct New<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub shortcode: Option<&'a str>,
    pub size_limit: &'a str,
    pub error_messages: &'a str,
    pub errors: &'a dyn Fn(&str) -> Vec<String>,
}

pub fn page_title(locale: &str) -> String {
    title(locale, TITLE_KEY)
}

pub fn render(view: &New<'_>) -> String {
    let mut shortcode = Input::new(OBJECT_NAME, "shortcode", Kind::String, "with_label");
    shortcode.label = Some(t(view.locale, "admin.custom_emojis.shortcode").to_owned());
    shortcode.hint = Some(escape_once_html(t(
        view.locale,
        "admin.custom_emojis.shortcode_hint",
    )));
    shortcode.value = view.shortcode.map(str::to_owned);
    shortcode.errors = (view.errors)("shortcode");

    let mut image = Input::new(OBJECT_NAME, "image", Kind::File, "with_label");
    image.label = Some(simple_form::label_translation(
        view.locale,
        &[OBJECT_NAME],
        None,
        "image",
        &simple_form::humanize("image"),
    ));
    image.hint = Some(escape_once_html(&t_with(
        view.locale,
        "admin.custom_emojis.image_hint",
        &[("size", view.size_limit)],
    )));
    image.errors = (view.errors)("image");
    image.input_html = vec![("accept".to_owned(), AttrValue::str(IMAGE_MIME_TYPES))];

    let body = format!(
        "{}\n<div class=\"fields-group\">\n{}\n</div>\n<div class=\"fields-group\">\n{}\n</div>\n\
         <div class=\"actions\">\n{}\n</div>\n",
        view.error_messages,
        simple_form::render(&shortcode),
        simple_form::render(&image),
        simple_form::button(
            "button",
            t(view.locale, "admin.custom_emojis.upload"),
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
            html: vec![
                ("novalidate".to_owned(), AttrValue::Boolean(true)),
                ("enctype".to_owned(), AttrValue::str("multipart/form-data")),
            ],
            authenticity_token: view.authenticity_token,
        },
        &body,
    )
}
