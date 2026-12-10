use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::admin::rules::{form, ASSOCIATION, OBJECT_NAME};
use crate::app::views::views_i18n::t;
use crate::config::propshaft::Assets;
use crate::vendor::action_view::{self, escape_once_html, AttrValue};
use crate::vendor::simple_form::{self, Input, Kind};

pub struct TranslationFields<'a> {
    pub locale: &'a str,
    pub index: &'a str,
    pub id: Option<i64>,
    pub language: Option<&'a str>,
    pub text: Option<&'a str>,
    pub hint: Option<&'a str>,
    pub languages: &'a [(String, String)],
    pub language_errors: &'a [String],
    pub text_errors: &'a [String],
    pub hint_errors: &'a [String],
    pub assets: &'a Assets,
}

pub fn object_name(index: &str) -> String {
    format!("{OBJECT_NAME}[{ASSOCIATION}_attributes][{index}]")
}

fn hidden(name: String, id: String, value: Option<String>) -> String {
    let mut attributes = vec![("type".to_owned(), AttrValue::str("hidden"))];
    if let Some(value) = value {
        attributes.push(("value".to_owned(), AttrValue::Str(value)));
    }
    attributes.push(("name".to_owned(), AttrValue::Str(name)));
    attributes.push(("id".to_owned(), AttrValue::Str(id)));
    action_view::self_closing("input", &attributes)
}

pub fn render(view: &TranslationFields<'_>) -> String {
    let object_name = object_name(view.index);
    let sanitized = simple_form::sanitized_object_name(&object_name);

    let mut language = Input::new(&object_name, "language", Kind::Select, "default");
    language.required_class_only = true;
    language.collection = view.languages.to_vec();
    language.value = view.language.map(str::to_owned);
    language.errors = view.language_errors.to_vec();
    language.wrapper_id_class = Some(format!("{OBJECT_NAME}_{ASSOCIATION}_language"));

    let mut text = Input::new(&object_name, "text", Kind::Text, "with_block_label");
    text.label = form::label(view.locale, "text").map(str::to_owned);
    text.hint = form::hint(view.locale, "text").map(str::to_owned);
    text.required_class_only = true;
    text.value = view.text.map(str::to_owned);
    text.errors = view.text_errors.to_vec();
    text.wrapper_id_class = Some(format!("{OBJECT_NAME}_{ASSOCIATION}_text"));
    text.input_html = vec![(
        "lang".to_owned(),
        match view.language {
            Some(language) => AttrValue::str(language),
            None => AttrValue::Nil,
        },
    )];

    let mut translation_hint = Input::new(&object_name, "hint", Kind::Text, "with_block_label");
    translation_hint.label = form::label(view.locale, "hint").map(str::to_owned);
    translation_hint.hint = form::hint(view.locale, "hint").map(str::to_owned);
    translation_hint.value = view.hint.map(str::to_owned);
    translation_hint.errors = view.hint_errors.to_vec();
    translation_hint.wrapper_id_class = Some(format!("{OBJECT_NAME}_{ASSOCIATION}_hint"));
    translation_hint.input_html = text.input_html.clone();

    let id_field = match view.id {
        Some(id) => format!(
            "{}\n",
            hidden(
                format!("{object_name}[id]"),
                format!("{sanitized}_id"),
                Some(id.to_string()),
            )
        ),
        None => "\n".to_owned(),
    };

    // Cocoon's `f.hidden_field :_destroy, value: f.object._destroy`: the explicit
    // value option comes first, and `_destroy` is `marked_for_destruction?`.
    let destroy = action_view::self_closing(
        "input",
        &[
            ("value".to_owned(), AttrValue::str("false")),
            ("type".to_owned(), AttrValue::str("hidden")),
            (
                "name".to_owned(),
                AttrValue::Str(format!("{object_name}[_destroy]")),
            ),
            (
                "id".to_owned(),
                AttrValue::Str(format!("{sanitized}__destroy")),
            ),
        ],
    );

    let state = if view.id.is_some() {
        "existing"
    } else {
        "dynamic"
    };

    format!(
        "<tr class=\"nested-fields\">\n<td>\n<div class=\"fields-row\">\n\
         <div class=\"fields-row__column fields-group\">\n{}\n</div>\n\
         <div class=\"fields-row__column fields-group\">\n{id_field}{destroy}\
         <a class=\"table-action-link remove_fields {state}\" href=\"#\">{}{}\n</a></div>\n</div>\n\
         <div class=\"fields-group\">\n{}\n</div>\n\
         <div class=\"fields-group\">\n{}\n</div>\n</td>\n</tr>\n",
        simple_form::render(&language),
        material_symbol(view.assets, "close"),
        escape_once_html(t(view.locale, "filters.index.delete")),
        simple_form::render(&text),
        simple_form::render(&translation_hint)
    )
}
