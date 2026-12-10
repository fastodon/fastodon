use crate::app::views::settings::preferences::{boolean, form, SETTINGS_OBJECT_NAME};
use crate::app::views::views_i18n::{t, title};
use crate::vendor::action_view::escape_once_html;
use crate::vendor::simple_form::{self, Input, Kind};

pub const FORM_ID: &str = "edit_preferences";

pub const QUOTE_POLICIES: [&str; 3] = ["public", "followers", "nobody"];

pub struct PostingDefaults<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub error_messages: &'a str,
    /// `Status.selectable_visibilities`.
    pub visibilities: &'a [&'a str],
    /// `current_user.setting_default_privacy`.
    pub default_privacy: &'a str,
    pub split_default_privacy: &'a str,
    pub split_default_privacy_discoverable: bool,
    pub default_quote_policy: &'a str,
    pub languages: &'a [(String, String)],
    pub default_language: Option<&'a str>,
    pub default_sensitive: bool,
}

pub fn page_title(locale: &str) -> String {
    title(locale, "preferences.posting_defaults")
}

pub fn heading_actions(locale: &str) -> String {
    super::heading_actions(locale, FORM_ID)
}

fn visibility_label(locale: &str, visibility: &str) -> String {
    if visibility == "private" {
        return t(locale, "statuses.visibilities.private").to_owned();
    }
    format!(
        "{} - {}",
        t(locale, &format!("statuses.visibilities.{visibility}")),
        t(locale, &format!("statuses.visibilities.{visibility}_long"))
    )
}

pub fn render(view: &PostingDefaults<'_>) -> String {
    let mut privacy = Input::new(
        SETTINGS_OBJECT_NAME,
        "split_default_privacy",
        Kind::Select,
        "with_label",
    );
    privacy.label = simple_form::translate(view.locale, "labels.defaults.setting_default_privacy")
        .map(str::to_owned);
    privacy.collection = view
        .visibilities
        .iter()
        .filter(|visibility| **visibility != "unlisted")
        .map(|visibility| {
            (
                visibility_label(view.locale, visibility),
                (*visibility).to_owned(),
            )
        })
        .collect();
    privacy.value = Some(view.split_default_privacy.to_owned());

    let mut discoverable = boolean(
        "split_default_privacy_discoverable",
        simple_form::translate(
            view.locale,
            "labels.defaults.setting_split_default_privacy_discoverable",
        )
        .unwrap_or_default(),
        None,
        view.split_default_privacy_discoverable,
    );
    discoverable.disabled = view.split_default_privacy == "private";

    let mut quote = Input::new(
        SETTINGS_OBJECT_NAME,
        "default_quote_policy",
        Kind::Select,
        "with_label",
    );
    quote.label =
        simple_form::translate(view.locale, "labels.defaults.setting_default_quote_policy")
            .map(str::to_owned);
    quote.collection = QUOTE_POLICIES
        .iter()
        .map(|policy| {
            (
                t(view.locale, &format!("statuses.quote_policies.{policy}")).to_owned(),
                (*policy).to_owned(),
            )
        })
        .collect();
    quote.value = Some(view.default_quote_policy.to_owned());
    quote.disabled = view.default_privacy == "private";
    quote.hint = matches!(view.default_privacy, "unlisted" | "private")
        .then(|| {
            super::hint(
                view.locale,
                &format!(
                    "hints.defaults.setting_default_quote_policy_{}",
                    view.default_privacy
                ),
            )
        })
        .flatten();
    quote.wrapper_html_data = vec![
        (
            "unlisted-hint".to_owned(),
            simple_form::translate(
                view.locale,
                "hints.defaults.setting_default_quote_policy_unlisted",
            )
            .unwrap_or_default()
            .to_owned(),
        ),
        (
            "private-hint".to_owned(),
            simple_form::translate(
                view.locale,
                "hints.defaults.setting_default_quote_policy_private",
            )
            .unwrap_or_default()
            .to_owned(),
        ),
    ];

    let mut language = Input::new(
        SETTINGS_OBJECT_NAME,
        "default_language",
        Kind::Select,
        "with_label",
    );
    language.label =
        simple_form::translate(view.locale, "labels.defaults.setting_default_language")
            .map(str::to_owned);
    let mut collection = vec![(
        t(view.locale, "statuses.default_language").to_owned(),
        String::new(),
    )];
    collection.extend(view.languages.iter().cloned());
    language.collection = collection;
    language.value = view.default_language.map(str::to_owned);

    let sensitive = boolean(
        "default_sensitive",
        simple_form::translate(view.locale, "labels.defaults.setting_default_sensitive")
            .unwrap_or_default(),
        super::hint(view.locale, "hints.defaults.setting_default_sensitive"),
        view.default_sensitive,
    );

    let body = format!(
        "{}\n<div class=\"flash-message\">{}</div>\n\
         <div class=\"fields-group\">\n{}\n</div>\n\
         <div class=\"fields-group\">\n{}\n</div>\n\
         <div class=\"fields-group\">\n{}\n</div>\n\
         <div class=\"fields-group\">\n{}\n</div>\n\
         <div class=\"fields-group\">\n{}\n</div>\n",
        view.error_messages,
        escape_once_html(t(view.locale, "posting_defaults.explanation")),
        simple_form::render(&privacy),
        simple_form::render(&discoverable),
        simple_form::render(&quote),
        simple_form::render(&language),
        simple_form::render(&sensitive),
    );

    form(view.url, FORM_ID, view.authenticity_token, &body)
}
