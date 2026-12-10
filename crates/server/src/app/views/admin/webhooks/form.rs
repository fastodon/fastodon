use crate::app::views::admin::webhooks::{OBJECT_NAME, TEMPLATE_PLACEHOLDER, URL_PLACEHOLDER};
use crate::app::views::views_i18n::t;
use crate::vendor::action_view::{self, AttrValue, Content};
use crate::vendor::simple_form::{self, Input, Kind};

pub const EVENTS: [&str; 7] = [
    "account.approved",
    "account.created",
    "account.updated",
    "report.created",
    "report.updated",
    "status.created",
    "status.updated",
];

pub struct Fields<'a> {
    pub locale: &'a str,
    pub url: Option<&'a str>,
    pub template: Option<&'a str>,
    pub events: &'a [String],
    pub disabled_events: &'a [String],
    pub error_messages: &'a str,
    pub errors: &'a dyn Fn(&str) -> Vec<String>,
}

pub fn render(view: &Fields<'_>) -> String {
    let mut url = Input::new(OBJECT_NAME, "url", Kind::Url, "with_block_label");
    url.translate_label_and_hint_or_humanize(view.locale);
    // `validates :url, presence: true`
    url.required_class_only = true;
    url.value = view.url.map(str::to_owned);
    url.errors = (view.errors)("url");
    url.input_html = vec![("placeholder".to_owned(), AttrValue::str(URL_PLACEHOLDER))];

    let mut events = Input::new(OBJECT_NAME, "events", Kind::CheckBoxes, "with_block_label");
    events.translate_label_and_hint_or_humanize(view.locale);
    // `validates :events, presence: true`
    events.required_class_only = true;
    events.collection = EVENTS
        .iter()
        .map(|event| {
            (
                action_view::tag("samp", Some(&Content::text(*event)), &[]),
                (*event).to_owned(),
            )
        })
        .collect();
    events.collection_html_labels = true;
    events.collection_wrapper_tag = Some("ul".to_owned());
    events.item_wrapper_tag = Some("li".to_owned());
    events.selected = view.events.to_vec();
    events.disabled_values = view.disabled_events.to_vec();
    events.errors = (view.errors)("events");

    // `webhooks.template` is a text column.
    let mut template = Input::new(OBJECT_NAME, "template", Kind::Text, "with_block_label");
    template.translate_label_and_hint_or_humanize(view.locale);
    template.value = view.template.map(str::to_owned);
    template.errors = (view.errors)("template");
    template.input_html = vec![(
        "placeholder".to_owned(),
        AttrValue::str(TEMPLATE_PLACEHOLDER),
    )];

    format!(
        "{}\n<div class=\"fields-group\">\n{}\n</div>\n<div class=\"fields-group\">\n{}\n</div>\n\
         <div class=\"fields-group\">\n{}\n</div>\n",
        view.error_messages,
        simple_form::render(&url),
        simple_form::render(&events),
        simple_form::render(&template),
    )
}

pub fn actions(locale: &str, label_key: &str) -> String {
    format!(
        "<div class=\"actions\">\n{}\n</div>\n",
        simple_form::button("button", t(locale, label_key), "submit")
    )
}
