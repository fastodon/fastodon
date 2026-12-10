use crate::app::views::settings::preferences::{boolean, form, OBJECT_NAME};
use crate::app::views::views_i18n::{t, title};
use crate::vendor::action_view::escape_once_html;
use crate::vendor::simple_form::{self, Input, Kind};

pub const FORM_ID: &str = "edit_preferences";

pub struct Other<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub error_messages: &'a str,
    pub aggregate_reblogs: bool,
    pub languages: &'a [(String, String)],
    pub chosen_languages: &'a [String],
}

pub fn page_title(locale: &str) -> String {
    title(locale, "settings.preferences")
}

pub fn heading_actions(locale: &str) -> String {
    super::heading_actions(locale, FORM_ID)
}

pub fn render(view: &Other<'_>) -> String {
    let mut aggregate = boolean(
        "aggregate_reblogs",
        simple_form::translate(view.locale, "labels.defaults.setting_aggregate_reblogs")
            .unwrap_or_default(),
        super::hint(view.locale, "hints.defaults.setting_aggregate_reblogs"),
        view.aggregate_reblogs,
    );
    aggregate.recommended = Some(super::recommendation(view.locale));

    let mut chosen = Input::new(
        OBJECT_NAME,
        "chosen_languages",
        Kind::CheckBoxes,
        "with_block_label",
    );
    chosen.label = simple_form::translate_from_namespace(
        view.locale,
        "labels",
        &["user"],
        None,
        "chosen_languages",
    )
    .map(str::to_owned);
    chosen.hint = simple_form::translate_from_namespace(
        view.locale,
        "hints",
        &["user"],
        None,
        "chosen_languages",
    )
    .map(escape_once_html);
    chosen.collection = view.languages.to_vec();
    chosen.collection_wrapper_tag = Some("ul".to_owned());
    chosen.item_wrapper_tag = Some("li".to_owned());
    chosen.selected = view.chosen_languages.to_vec();

    let body = format!(
        "{}\n<div class=\"fields-group\">\n{}\n</div>\n<h2>{}</h2>\n\
         <div class=\"fields-group\">\n{}\n</div>\n<div class=\"actions\">\n{}\n</div>\n",
        view.error_messages,
        simple_form::render(&aggregate),
        escape_once_html(t(view.locale, "preferences.public_timelines")),
        simple_form::render(&chosen),
        simple_form::button("button", t(view.locale, "generic.save_changes"), "submit"),
    );

    form(view.url, FORM_ID, view.authenticity_token, &body)
}
