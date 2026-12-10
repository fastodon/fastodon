use crate::app::helpers::admin_helpers::settings::discovery_helper;
use crate::app::helpers::authorized_fetch_helper::Mode;
use crate::app::views::admin::settings::{
    actions, boolean, form, group, lead, recommendation, section_heading, OBJECT_NAME,
};
use crate::app::views::views_i18n::t;
use crate::models::form::admin_settings::AUTHORIZED_FETCH_MODES;
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};
use crate::vendor::simple_form::{self, Input, Kind};

pub const TITLE_KEY: &str = "admin.settings.external.title";

pub struct Show<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub opt_in_server_directory: bool,
    pub opt_in_server_recommendation: bool,
    pub allow_referrer_origin: bool,
    pub activity_api_enabled: bool,
    pub peers_api_enabled: bool,
    /// The form's `authorized_fetch`, which is `authorized_fetch_mode`.
    pub authorized_fetch: Mode,
    pub authorized_fetch_overridden: bool,
    pub error_messages: &'a str,
    pub errors: &'a dyn Fn(&str) -> Vec<String>,
}

/// A `boolean` whose label and hint are `t` keys of the page.
fn described(locale: &str, attribute: &str, checked: bool, label: &str, hint: &str) -> Input {
    let mut input = boolean(locale, attribute, checked);
    input.label = Some(t(locale, label).to_owned());
    input.hint = Some(escape_once_html(t(locale, hint)));
    input
}

/// The `label_method`: the mode's name and its hint span. `I18n.t` is not `html_safe`, so both
/// are escaped.
fn mode_label(locale: &str, mode: Mode) -> String {
    let mode = mode.as_str();
    format!(
        "{}{}",
        escape_once_html(t(
            locale,
            &format!("admin.settings.security.authorized_fetch_modes.{mode}")
        )),
        action_view::content_tag(
            "span",
            Some(&Content::text(t(
                locale,
                &format!("admin.settings.security.authorized_fetch_hints.{mode}")
            ))),
            &[("class".to_owned(), AttrValue::str("hint"))],
        )
    )
}

pub fn render(view: &Show<'_>) -> String {
    let directory = described(
        view.locale,
        "opt_in_server_directory",
        view.opt_in_server_directory,
        "admin.settings.external.opt_in_server_directory.title",
        "admin.settings.external.opt_in_server_directory.description",
    );
    let recommendation_input = described(
        view.locale,
        "opt_in_server_recommendation",
        view.opt_in_server_recommendation,
        "admin.settings.external.opt_in_server_recommendation.title",
        "admin.settings.external.opt_in_server_recommendation.description",
    );
    let referrer = described(
        view.locale,
        "allow_referrer_origin",
        view.allow_referrer_origin,
        "admin.settings.allow_referrer_origin.title",
        "admin.settings.allow_referrer_origin.desc",
    );

    let mut activity = boolean(
        view.locale,
        "activity_api_enabled",
        view.activity_api_enabled,
    );
    activity.recommended = Some(recommendation(view.locale, "recommended"));

    let mut peers = boolean(view.locale, "peers_api_enabled", view.peers_api_enabled);
    peers.recommended = Some(recommendation(view.locale, "recommended"));

    let mut fetch = Input::new(
        OBJECT_NAME,
        "authorized_fetch",
        Kind::RadioButtons,
        "with_block_label",
    );
    fetch.label = Some(t(view.locale, "admin.settings.security.authorized_fetch").to_owned());
    fetch.hint = Some(discovery_helper::authorized_fetch_hint_text(view.locale));
    fetch.collection = AUTHORIZED_FETCH_MODES
        .iter()
        .map(|mode| (mode_label(view.locale, *mode), mode.as_str().to_owned()))
        .collect();
    fetch.collection_html_labels = true;
    fetch.value = Some(view.authorized_fetch.as_str().to_owned());
    fetch.disabled = view.authorized_fetch_overridden;
    fetch.recommended =
        discovery_helper::authorized_fetch_recommended_value(view.authorized_fetch_overridden)
            .map(|key| recommendation(view.locale, key));
    fetch.warning_hint = discovery_helper::authorized_fetch_warning_hint_text(
        view.locale,
        view.authorized_fetch_overridden,
    );
    fetch.errors = (view.errors)("authorized_fetch");

    let body = [
        format!("{}\n", view.error_messages),
        lead(view.locale, "admin.settings.external.preamble"),
        section_heading(view.locale, "admin.settings.external.directory"),
        group(simple_form::render(&directory)),
        group(simple_form::render(&recommendation_input)),
        section_heading(view.locale, "admin.settings.external.privacy"),
        group(simple_form::render(&referrer)),
        section_heading(view.locale, "admin.settings.external.publish_statistics"),
        group(simple_form::render(&activity)),
        group(simple_form::render(&peers)),
        section_heading(
            view.locale,
            "admin.settings.security.federation_authentication",
        ),
        group(simple_form::render(&fetch)),
        actions(view.locale),
    ]
    .concat();

    form(view.url, view.authenticity_token, false, &body)
}
