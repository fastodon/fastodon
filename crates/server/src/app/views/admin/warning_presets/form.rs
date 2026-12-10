use crate::app::views::admin::warning_presets::OBJECT_NAME;
use crate::app::views::views_i18n::t;
use crate::models::account_warning_preset::ACTIONS;
use crate::vendor::simple_form::{self, Input, Kind};

pub struct FormFields<'a> {
    pub locale: &'a str,
    pub title: Option<&'a str>,
    pub text: Option<&'a str>,
    pub action_category: &'a str,
    pub title_errors: &'a [String],
    pub text_errors: &'a [String],
    pub action_category_errors: &'a [String],
}

pub fn render(view: &FormFields<'_>) -> String {
    let mut title = Input::new(OBJECT_NAME, "title", Kind::String, "with_block_label");
    title.translate_label_and_hint(view.locale);
    title.value = view.title.map(str::to_owned);
    title.errors = view.title_errors.to_vec();

    // `account_warning_presets.text` is a text column, and `validates :text, presence: true`.
    let mut text = Input::new(OBJECT_NAME, "text", Kind::Text, "with_block_label");
    text.translate_label_and_hint(view.locale);
    text.required_class_only = true;
    text.value = view.text.map(str::to_owned);
    text.errors = view.text_errors.to_vec();

    let mut action_category = Input::new(
        OBJECT_NAME,
        "action_category",
        Kind::Select,
        "with_block_label",
    );
    action_category.translate_label_and_hint(view.locale);
    action_category.collection = ACTIONS
        .iter()
        .map(|action| {
            (
                t(
                    view.locale,
                    &format!("admin.warning_presets.dropdown.{action}"),
                )
                .to_owned(),
                (*action).to_owned(),
            )
        })
        .collect();
    action_category.include_blank = true;
    action_category.value = Some(view.action_category.to_owned());
    action_category.errors = view.action_category_errors.to_vec();

    format!(
        "<div class=\"fields-group\">\n{}\n</div>\n<div class=\"fields-group\">\n{}\n</div>\n\
         <div class=\"fields-group\">\n{}\n</div>\n",
        simple_form::render(&title),
        simple_form::render(&text),
        simple_form::render(&action_category)
    )
}
