use crate::app::views::admin::settings::appearance::{thumbnail, Upload};
use crate::app::views::admin::settings::{actions, form, OBJECT_NAME};
use crate::app::views::views_i18n::t;
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};
use crate::vendor::simple_form::{self, Input, Kind};

pub const TITLE_KEY: &str = "admin.settings.branding.title";

pub const DESCRIPTION_LIMIT: usize = 200;

pub const LANDING_PAGE: [&str; 4] = ["trends", "overview", "local_feed", "about"];

pub const UPLOAD_MIME_TYPES: &str = "image/jpeg,image/png,image/gif,image/webp";

pub struct Show<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub site_title: &'a str,
    pub site_contact_username: &'a str,
    pub site_contact_email: &'a str,
    pub site_short_description: &'a str,
    pub thumbnail_description: &'a str,
    pub landing_page: &'a str,
    pub thumbnail: Option<&'a Upload<'a>>,
    pub favicon: Option<&'a Upload<'a>>,
    pub app_icon: Option<&'a Upload<'a>>,
    pub error_messages: &'a str,
    pub errors: &'a dyn Fn(&str) -> Vec<String>,
}

fn labelled_input(
    locale: &str,
    attribute: &str,
    kind: Kind,
    wrapper: &str,
    value: &str,
    errors: Vec<String>,
) -> Input {
    let mut input = Input::new(OBJECT_NAME, attribute, kind, wrapper);
    input.translate_label_and_hint(locale);
    input.value = Some(value.to_owned());
    input.errors = errors;
    input
}

fn upload_input(locale: &str, attribute: &str, accept: bool, errors: Vec<String>) -> Input {
    let mut input = Input::new(OBJECT_NAME, attribute, Kind::File, "with_block_label");
    input.translate_label_and_hint(locale);
    input.errors = errors;
    if accept {
        input.input_html = vec![("accept".to_owned(), AttrValue::str(UPLOAD_MIME_TYPES))];
    }
    input
}

fn landing_page_label(locale: &str, page: &str) -> String {
    format!(
        "{}{}",
        escape_once_html(t(
            locale,
            &format!("admin.settings.landing_page.values.{page}")
        )),
        action_view::tag(
            "span",
            Some(&Content::text(t(
                locale,
                &format!("admin.settings.landing_page.hints.{page}_html")
            ))),
            &[("class".to_owned(), AttrValue::str("hint"))],
        )
    )
}

fn upload_column(locale: &str, upload: Option<&Upload<'_>>) -> String {
    match upload {
        Some(upload) => thumbnail(locale, upload),
        None => String::new(),
    }
}

pub fn render(view: &Show<'_>) -> String {
    let title = labelled_input(
        view.locale,
        "site_title",
        Kind::String,
        "with_label",
        view.site_title,
        (view.errors)("site_title"),
    );
    let contact_username = labelled_input(
        view.locale,
        "site_contact_username",
        Kind::String,
        "with_label",
        view.site_contact_username,
        (view.errors)("site_contact_username"),
    );
    let contact_email = labelled_input(
        view.locale,
        "site_contact_email",
        Kind::Email,
        "with_label",
        view.site_contact_email,
        (view.errors)("site_contact_email"),
    );

    let mut short = labelled_input(
        view.locale,
        "site_short_description",
        Kind::Text,
        "with_block_label",
        view.site_short_description,
        (view.errors)("site_short_description"),
    );
    short.input_html = vec![
        ("rows".to_owned(), AttrValue::str("2")),
        (
            "maxlength".to_owned(),
            AttrValue::Str(DESCRIPTION_LIMIT.to_string()),
        ),
    ];

    let thumbnail_input = upload_input(view.locale, "thumbnail", false, (view.errors)("thumbnail"));
    let thumbnail_description = if view.thumbnail.is_some() {
        let mut input = labelled_input(
            view.locale,
            "thumbnail_description",
            Kind::Text,
            "with_block_label",
            view.thumbnail_description,
            (view.errors)("thumbnail_description"),
        );
        input.input_html = vec![
            ("rows".to_owned(), AttrValue::str("2")),
            (
                "maxlength".to_owned(),
                AttrValue::Str(DESCRIPTION_LIMIT.to_string()),
            ),
        ];
        format!("{}\n", simple_form::render(&input))
    } else {
        String::new()
    };

    let favicon = upload_input(view.locale, "favicon", true, (view.errors)("favicon"));
    let app_icon = upload_input(view.locale, "app_icon", true, (view.errors)("app_icon"));

    let mut landing = Input::new(
        OBJECT_NAME,
        "landing_page",
        Kind::RadioButtons,
        "with_block_label",
    );
    landing.translate_label_and_hint(view.locale);
    landing.collection = LANDING_PAGE
        .iter()
        .map(|page| (landing_page_label(view.locale, page), (*page).to_owned()))
        .collect();
    landing.collection_html_labels = true;
    landing.value = Some(view.landing_page.to_owned());
    landing.errors = (view.errors)("landing_page");

    let body = format!(
        "{}\n<p class=\"lead\">{}</p>\n<div class=\"fields-group\">\n{}\n</div>\n\
         <div class=\"fields-row\">\n\
         <div class=\"fields-row__column fields-row__column-6 fields-group\">\n{}\n</div>\n\
         <div class=\"fields-row__column fields-row__column-6 fields-group\">\n{}\n</div>\n</div>\n\
         <div class=\"fields-group\">\n{}\n</div>\n\
         <div class=\"fields-row\">\n\
         <div class=\"fields-row__column fields-row__column-6 fields-group\">\n{}\n{thumbnail_description}</div>\n\
         <div class=\"fields-row__column fields-row__column-6 fields-group\">\n{}</div>\n</div>\n\
         <div class=\"fields-row\">\n\
         <div class=\"fields-row__column fields-row__column-6 fields-group\">\n{}\n</div>\n\
         <div class=\"fields-row__column fields-row__column-6 fields-group\">\n{}</div>\n</div>\n\
         <div class=\"fields-row\">\n\
         <div class=\"fields-row__column fields-row__column-6 fields-group\">\n{}\n</div>\n\
         <div class=\"fields-row__column fields-row__column-6 fields-group\">\n{}</div>\n</div>\n\
         <div class=\"fields-group\">\n{}\n</div>\n{}",
        view.error_messages,
        escape_once_html(t(view.locale, "admin.settings.branding.preamble")),
        simple_form::render(&title),
        simple_form::render(&contact_username),
        simple_form::render(&contact_email),
        simple_form::render(&short),
        simple_form::render(&thumbnail_input),
        upload_column(view.locale, view.thumbnail),
        simple_form::render(&favicon),
        upload_column(view.locale, view.favicon),
        simple_form::render(&app_icon),
        upload_column(view.locale, view.app_icon),
        simple_form::render(&landing),
        actions(view.locale)
    );

    form(view.url, view.authenticity_token, true, &body)
}
