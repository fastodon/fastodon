use crate::app::views::views_i18n::{t, title};
use crate::vendor::action_view::{escape_once_html, AttrValue};
use crate::vendor::ruby_datetime::localized_datetime;
use crate::vendor::simple_form::{self, Form, Input, Kind, Record};

pub const OBJECT_NAME: &str = "form_import";

pub const DOM_CLASS: &str = "form_import";

pub const CONSTRUCTIVE_TYPES: [&str; 3] = ["following", "bookmarks", "lists"];

pub const DESTRUCTIVE_TYPES: [&str; 4] =
    ["muting", "blocking", "domain_blocking", "custom_filters"];

pub const MODES: [&str; 2] = ["merge", "overwrite"];

pub struct Recent<'a> {
    pub dom_id: String,
    pub type_name: &'a str,
    pub state_link: &'a str,
    pub imported_items: i32,
    pub total_items: i32,
    pub created_at: chrono::NaiveDateTime,
    pub failures: &'a str,
}

pub struct Index<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub selected_type: Option<&'a str>,
    /// `Form::Import#mode`: `overwrite` or `merge`.
    pub mode: &'a str,
    pub data_errors: &'a [String],
    pub recent: &'a [Recent<'a>],
}

pub fn page_title(locale: &str) -> String {
    title(locale, "settings.import")
}

fn group(locale: &str, key: &str, types: &[&str]) -> (String, Vec<(String, String)>) {
    (
        t(locale, &format!("imports.type_groups.{key}")).to_owned(),
        types
            .iter()
            .map(|value| {
                (
                    t(locale, &format!("imports.types.{value}")).to_owned(),
                    (*value).to_owned(),
                )
            })
            .collect(),
    )
}

pub fn render(view: &Index<'_>) -> String {
    let mut kind = Input::new(OBJECT_NAME, "type", Kind::GroupedSelect, "with_block_label");
    kind.label = simple_form::translate_from_namespace(
        view.locale,
        "labels",
        &["form_import"],
        None,
        "type",
    )
    .map(str::to_owned);
    kind.hint = Some(escape_once_html(t(view.locale, "imports.preface")));
    kind.grouped_collection = vec![
        group(view.locale, "constructive", &CONSTRUCTIVE_TYPES),
        group(view.locale, "destructive", &DESTRUCTIVE_TYPES),
    ];
    kind.value = view.selected_type.map(str::to_owned);
    // `validates :type, presence: true`
    kind.required_class_only = true;

    let mut data = Input::new(OBJECT_NAME, "data", Kind::File, "with_block_label");
    data.label = simple_form::translate_from_namespace(
        view.locale,
        "labels",
        &["form_import"],
        None,
        "data",
    )
    .map(str::to_owned);
    data.hint = simple_form::translate(view.locale, "hints.imports.data").map(escape_once_html);
    data.errors = view.data_errors.to_vec();
    // `validates :data, presence: true`
    data.required_class_only = true;

    let mut mode = Input::new(OBJECT_NAME, "mode", Kind::RadioButtons, "default");
    mode.show_label = false;
    mode.collection = MODES
        .iter()
        .map(|value| {
            (
                format!(
                    "{}<span class=\"hint\">{}</span>",
                    escape_once_html(t(view.locale, &format!("imports.modes.{value}"))),
                    escape_once_html(t(view.locale, &format!("imports.modes.{value}_long")))
                ),
                (*value).to_owned(),
            )
        })
        .collect();
    mode.collection_html_labels = true;
    mode.collection_wrapper_tag = Some("ul".to_owned());
    mode.item_wrapper_tag = Some("li".to_owned());
    mode.selected = vec![view.mode.to_owned()];

    let body = format!(
        "<div class=\"fields-group\">\n{}\n</div>\n<div class=\"fields-row\">\n\
         <div class=\"fields-group fields-row__column fields-row__column-6\">\n{}\n</div>\n\
         <div class=\"fields-group fields-row__column fields-row__column-6\">\n{}\n</div>\n</div>\n\
         <div class=\"actions\">\n{}\n</div>\n",
        simple_form::render(&kind),
        simple_form::render(&data),
        simple_form::render(&mode),
        simple_form::button("button", t(view.locale, "imports.upload"), "submit"),
    );

    let form = simple_form::form_for(
        &Form {
            record: Record::Model {
                dom_class: DOM_CLASS,
                persisted_id: None,
            },
            as_name: None,
            url: view.url,
            html: vec![("enctype".to_owned(), AttrValue::str("multipart/form-data"))],
            authenticity_token: view.authenticity_token,
        },
        &body,
    );

    if view.recent.is_empty() {
        return form;
    }

    let rows: String = view
        .recent
        .iter()
        .map(|entry| {
            let formatted = localized_datetime(entry.created_at, view.locale);
            format!(
                "<tr id=\"{}\">\n<td>{}</td>\n<td>\n{}\n</td>\n<td>\n{} / {}\n</td>\n<td>\n\
                 <time class=\"formatted\" datetime=\"{}\" title=\"{}\">\n{}\n</time>\n</td>\n\
                 <td>\n{}</td>\n</tr>\n",
                escape_once_html(&entry.dom_id),
                escape_once_html(entry.type_name),
                entry.state_link,
                entry.imported_items,
                entry.total_items,
                crate::vendor::ruby_datetime::naive_time_iso8601(entry.created_at),
                escape_once_html(&formatted),
                escape_once_html(&formatted),
                entry.failures,
            )
        })
        .collect();

    format!(
        "{form}<hr class=\"spacer\">\n<h3 class=\"heading-medium\">{}</h3>\n\
         <div class=\"table-wrapper\">\n<table class=\"table\">\n<thead>\n<tr>\n\
         <th>{}</th>\n<th>{}</th>\n<th>{}</th>\n<th>{}</th>\n<th>{}</th>\n</tr>\n</thead>\n\
         <tbody>\n{rows}</tbody>\n</table>\n</div>\n",
        escape_once_html(t(view.locale, "imports.recent_imports")),
        escape_once_html(t(view.locale, "imports.type")),
        escape_once_html(t(view.locale, "imports.status")),
        escape_once_html(t(view.locale, "imports.imported")),
        escape_once_html(t(view.locale, "imports.time_started")),
        escape_once_html(t(view.locale, "imports.failures")),
    )
}
