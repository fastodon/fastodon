use crate::app::views::admin::username_blocks::OBJECT_NAME;
use crate::app::views::views_i18n::t;
use crate::vendor::action_view::AttrValue;
use crate::vendor::simple_form::{self, Input, Kind};

pub const USERNAME_LENGTH_LIMIT: usize = 30;

pub const COMPARISONS: [&str; 2] = ["equals", "contains"];

pub struct FormFields<'a> {
    pub locale: &'a str,
    pub username: Option<&'a str>,
    pub comparison: &'a str,
    pub allow_with_approval: bool,
    pub username_errors: &'a [String],
}

pub fn render(view: &FormFields<'_>) -> String {
    let mut username = Input::new(OBJECT_NAME, "username", Kind::String, "with_block_label");
    username.translate_label_and_hint(view.locale);
    username.required_class_only = true;
    username.value = view.username.map(str::to_owned);
    username.errors = view.username_errors.to_vec();
    username.input_html = vec![
        ("autocomplete".to_owned(), AttrValue::str("new-password")),
        ("pattern".to_owned(), AttrValue::str("[a-zA-Z0-9_]+")),
        (
            "maxlength".to_owned(),
            AttrValue::Str(USERNAME_LENGTH_LIMIT.to_string()),
        ),
    ];

    let mut comparison = Input::new(OBJECT_NAME, "comparison", Kind::Select, "with_block_label");
    comparison.translate_label_and_hint(view.locale);
    comparison.collection = COMPARISONS
        .iter()
        .map(|value| {
            (
                t(
                    view.locale,
                    &format!("admin.username_blocks.comparison.{value}"),
                )
                .to_owned(),
                (*value).to_owned(),
            )
        })
        .collect();
    comparison.value = Some(view.comparison.to_owned());

    let mut allow = Input::new(
        OBJECT_NAME,
        "allow_with_approval",
        Kind::Boolean,
        "with_label",
    );
    allow.translate_label_and_hint(view.locale);
    allow.checked = view.allow_with_approval;

    format!(
        "<div class=\"fields-group\">\n{}\n</div>\n\
         <div class=\"fields-group\">\n{}\n</div>\n\
         <div class=\"fields-group\">\n{}\n</div>\n",
        simple_form::render(&username),
        simple_form::render(&comparison),
        simple_form::render(&allow)
    )
}
