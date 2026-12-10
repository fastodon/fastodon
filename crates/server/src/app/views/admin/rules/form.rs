use crate::app::views::admin::rules::OBJECT_NAME;
use crate::vendor::simple_form::{self, Input, Kind};

pub struct FormFields<'a> {
    pub locale: &'a str,
    pub text: Option<&'a str>,
    pub hint: Option<&'a str>,
    pub text_errors: &'a [String],
    pub hint_errors: &'a [String],
}

pub fn label(locale: &str, attribute: &str) -> Option<&'static str> {
    simple_form::translate_from_namespace(locale, "labels", &[OBJECT_NAME], None, attribute)
}

pub fn hint(locale: &str, attribute: &str) -> Option<&'static str> {
    simple_form::translate_from_namespace(locale, "hints", &[OBJECT_NAME], None, attribute)
}

pub fn render(view: &FormFields<'_>) -> String {
    let mut text = Input::new(OBJECT_NAME, "text", Kind::Text, "with_block_label");
    text.label = label(view.locale, "text").map(str::to_owned);
    text.hint = hint(view.locale, "text").map(str::to_owned);
    text.required_class_only = true;
    text.value = view.text.map(str::to_owned);
    text.errors = view.text_errors.to_vec();

    let mut rule_hint = Input::new(OBJECT_NAME, "hint", Kind::Text, "with_block_label");
    rule_hint.label = label(view.locale, "hint").map(str::to_owned);
    rule_hint.hint = hint(view.locale, "hint").map(str::to_owned);
    rule_hint.value = view.hint.map(str::to_owned);
    rule_hint.errors = view.hint_errors.to_vec();

    format!(
        "<div class=\"fields-group\">\n{}\n</div>\n<div class=\"fields-group\">\n{}\n</div>\n",
        simple_form::render(&text),
        simple_form::render(&rule_hint)
    )
}
