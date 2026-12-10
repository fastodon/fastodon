use crate::app::views::admin::announcements::OBJECT_NAME;
use crate::vendor::action_view::AttrValue;
use crate::vendor::simple_form::{self, Input, Kind};

pub struct FormFields<'a> {
    pub locale: &'a str,
    pub starts_at: Option<&'a str>,
    pub ends_at: Option<&'a str>,
    pub all_day: bool,
    pub text: Option<&'a str>,
    pub scheduled_at: Option<&'a str>,
    pub published: bool,
    pub datetime_pattern: &'a str,
    pub datetime_placeholder: &'a str,
    pub errors: &'a dyn Fn(&str) -> Vec<String>,
}

fn datetime(view: &FormFields<'_>, attribute: &str, value: Option<&str>) -> Input {
    let mut input = Input::new(OBJECT_NAME, attribute, Kind::DateTime, "with_block_label");
    input.translate_label_and_hint(view.locale);
    input.value = value.map(str::to_owned);
    input.errors = (view.errors)(attribute);
    input.input_html = vec![
        ("pattern".to_owned(), AttrValue::str(view.datetime_pattern)),
        (
            "placeholder".to_owned(),
            AttrValue::str(view.datetime_placeholder),
        ),
    ];
    input
}

pub fn render(view: &FormFields<'_>) -> String {
    let starts_at = datetime(view, "starts_at", view.starts_at);
    let ends_at = datetime(view, "ends_at", view.ends_at);

    let mut all_day = Input::new(OBJECT_NAME, "all_day", Kind::Boolean, "with_label");
    all_day.translate_label_and_hint(view.locale);
    all_day.checked = view.all_day;

    let mut text = Input::new(OBJECT_NAME, "text", Kind::Text, "with_block_label");
    text.translate_label_and_hint(view.locale);
    text.value = view.text.map(str::to_owned);
    // `validates :text, presence: true`; browser validations are off.
    text.required_class_only = true;
    text.errors = (view.errors)("text");

    let scheduled = if view.published {
        String::new()
    } else {
        format!(
            "<div class=\"fields-group\">\n{}\n</div>\n",
            simple_form::render(&datetime(view, "scheduled_at", view.scheduled_at))
        )
    };

    format!(
        "<div class=\"fields-group\">\n{}\n{}\n</div>\n\
         <div class=\"fields-group\">\n{}\n</div>\n\
         <div class=\"fields-group\">\n{}\n</div>\n{scheduled}",
        simple_form::render(&starts_at),
        simple_form::render(&ends_at),
        simple_form::render(&all_day),
        simple_form::render(&text)
    )
}
