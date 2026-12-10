use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::views_i18n::t;
use crate::config::propshaft::Assets;
use crate::vendor::action_view::{self, AttrValue};
use crate::vendor::simple_form::{self, Input, Kind};

pub const OBJECT_NAME: &str = "custom_filter";
pub const ASSOCIATION: &str = "keywords";

pub struct KeywordFields<'a> {
    pub locale: &'a str,
    pub index: &'a str,
    pub id: Option<i64>,
    pub keyword: Option<&'a str>,
    pub whole_word: bool,
    pub keyword_errors: &'a [String],
    pub assets: &'a Assets,
}

pub fn object_name(index: &str) -> String {
    format!("{OBJECT_NAME}[{ASSOCIATION}_attributes][{index}]")
}

pub fn render(view: &KeywordFields<'_>) -> String {
    let object_name = object_name(view.index);

    let mut keyword = Input::new(&object_name, "keyword", Kind::String, "default");
    keyword.show_label = false;
    keyword.required_class_only = true;
    keyword.value = view.keyword.map(str::to_owned);
    keyword.errors = view.keyword_errors.to_vec();
    keyword.wrapper_id_class = Some(format!("{OBJECT_NAME}_{ASSOCIATION}_keyword"));

    let mut whole_word = Input::new(&object_name, "whole_word", Kind::Boolean, "default");
    whole_word.show_label = false;
    whole_word.checked = view.whole_word;

    let id_field = view
        .id
        .map(|id| {
            format!(
                "{}\n",
                action_view::self_closing(
                    "input",
                    &[
                        ("type".to_owned(), AttrValue::str("hidden")),
                        ("value".to_owned(), AttrValue::Str(id.to_string())),
                        (
                            "name".to_owned(),
                            AttrValue::Str(format!("{object_name}[id]"))
                        ),
                        (
                            "id".to_owned(),
                            AttrValue::Str(format!(
                                "{}_id",
                                simple_form::sanitized_object_name(&object_name)
                            ))
                        ),
                    ],
                )
            )
        })
        .unwrap_or_else(|| "\n".to_owned());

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
                AttrValue::Str(format!(
                    "{}__destroy",
                    simple_form::sanitized_object_name(&object_name)
                )),
            ),
        ],
    );

    let state = if view.id.is_some() {
        "existing"
    } else {
        "dynamic"
    };

    format!(
        "<tr class=\"nested-fields\">\n<td>{}</td>\n<td>\n\
         <div class=\"label_input__wrapper\">{}</div>\n</td>\n<td>\n{id_field}\
         {destroy}<a class=\"table-action-link remove_fields {state}\" href=\"#\">{}{}\n</a></td>\n</tr>\n",
        simple_form::render(&keyword),
        simple_form::render_input(&whole_word),
        material_symbol(view.assets, "close"),
        action_view::escape_once_html(t(view.locale, "filters.index.delete"))
    )
}
