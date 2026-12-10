use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::views_i18n::{t, title};
use crate::config::propshaft::Assets;
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};
use crate::vendor::number_helper;
use crate::vendor::simple_form::{self, Form, Input, Kind, Record};

pub const OBJECT_NAME: &str = "account";

pub const SETTINGS_OBJECT_NAME: &str = "account[settings]";

pub const DOM_CLASS: &str = "account";

pub const PROFILE_EDIT_PATH: &str = "/profile/edit";

pub const RELAY_PREFERENCES_PATH: &str = "/settings/relay_preferences";

pub struct Show<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub account_id: i64,
    pub authenticity_token: Option<&'a str>,
    pub error_messages: &'a str,
    pub discoverable: bool,
    pub unlocked: bool,
    pub indexable: bool,
    pub setting_indexable: bool,
    pub show_application: bool,
    /// `Relay.where(requires_opt_in: true).enabled.any?`: link to the relay preferences.
    pub opt_in_relays: bool,
    pub assets: &'a Assets,
    pub email_subscriptions: Option<EmailSubscriptions<'a>>,
}

pub struct EmailSubscriptions<'a> {
    pub enabled: bool,
    pub count: i64,
    pub setting: bool,
    pub locale: &'a str,
}

pub fn page_title(locale: &str) -> String {
    title(locale, "privacy.title")
}

pub fn heading(locale: &str) -> String {
    format!(
        "<h1>{}</h1>\n",
        escape_once_html(t(locale, "privacy.title"))
    )
}

fn account_boolean(locale: &str, attribute: &str, checked: bool) -> Input {
    let mut input = Input::new(OBJECT_NAME, attribute, Kind::Boolean, "with_label");
    input.label =
        simple_form::translate_from_namespace(locale, "labels", &["account"], None, attribute)
            .map(str::to_owned);
    input.hint =
        simple_form::translate_from_namespace(locale, "hints", &["account"], None, attribute)
            .map(escape_once_html);
    input.checked = checked;
    input
}

fn setting_boolean(locale: &str, attribute: &str, checked: bool) -> Input {
    let mut input = Input::new(SETTINGS_OBJECT_NAME, attribute, Kind::Boolean, "with_label");
    input.label =
        simple_form::translate_from_namespace(locale, "labels", &["settings"], None, attribute)
            .map(str::to_owned);
    input.hint =
        simple_form::translate_from_namespace(locale, "hints", &["settings"], None, attribute)
            .map(escape_once_html);
    input.checked = checked;
    input
}

fn group(body: &str) -> String {
    format!("<div class=\"fields-group\">\n{body}\n</div>\n")
}

fn section(locale: &str, heading_key: &str, hint_key: &str) -> String {
    format!(
        "<h2>{}</h2>\n<p class=\"lead\">{}</p>\n",
        escape_once_html(t(locale, heading_key)),
        t(locale, hint_key)
    )
}

pub fn render(view: &Show<'_>) -> String {
    let mut discoverable = account_boolean(view.locale, "discoverable", view.discoverable);
    discoverable.recommended = Some((
        "recommended".to_owned(),
        simple_form::translate(view.locale, "recommended")
            .unwrap_or_default()
            .to_owned(),
    ));

    let unlocked = account_boolean(view.locale, "unlocked", view.unlocked);
    let indexable = account_boolean(view.locale, "indexable", view.indexable);
    let setting_indexable = setting_boolean(view.locale, "indexable", view.setting_indexable);
    let show_application = setting_boolean(view.locale, "show_application", view.show_application);

    let relays = if view.opt_in_relays {
        format!(
            "<p class=\"lead\">\n{}\n{}\n</p>\n",
            t(view.locale, "privacy.relays_hint_html"),
            action_view::link_to(
                Some(&Content::text(t(view.locale, "privacy.view_relays"))),
                RELAY_PREFERENCES_PATH,
                &[] as &[(String, AttrValue)],
            )
        )
    } else {
        String::new()
    };

    let callout = format!(
        "<aside class=\"callout\">\n{}\n<div class=\"content\">\n<div class=\"body\">\n\
         <p class=\"title\">{}</p>\n<p>{}</p>\n</div>\n{}\n</div>\n</aside>\n",
        material_symbol(view.assets, "info"),
        escape_once_html(t(view.locale, "edit_profile.redesign_title")),
        escape_once_html(t(view.locale, "edit_profile.privacy_redesign_body")),
        action_view::link_to(
            Some(&Content::text(t(
                view.locale,
                "edit_profile.redesign_button"
            ))),
            PROFILE_EDIT_PATH,
            &[] as &[(String, AttrValue)],
        )
    );

    let subscriptions = match &view.email_subscriptions {
        None => String::new(),
        Some(subscriptions) => {
            let table = if subscriptions.count > 0 || subscriptions.enabled {
                let (badge, label) = if subscriptions.enabled {
                    ("positive", "email_subscriptions.active")
                } else {
                    ("negative", "email_subscriptions.inactive")
                };
                format!(
                    "<div class=\"table-wrapper\">\n<table class=\"table mini-table\">\n<tbody>\n\
                     <tr>\n<th>{}</th>\n<td>\n<span class=\"status-badge {badge}\">{}</span>\n</td>\n</tr>\n\
                     <tr>\n<th>{}</th>\n<td>{}</td>\n</tr>\n</tbody>\n</table>\n</div>\n",
                    escape_once_html(t(view.locale, "email_subscriptions.status")),
                    escape_once_html(t(view.locale, label)),
                    escape_once_html(t(view.locale, "email_subscriptions.subscribers")),
                    escape_once_html(
                        &number_helper::number_with_delimiter_for_locale(
                            subscriptions.count,
                            view.locale
                        )
                        .unwrap_or_else(|| subscriptions.count.to_string())
                    ),
                )
            } else {
                String::new()
            };
            format!(
                "{}{table}{}",
                section(
                    view.locale,
                    "privacy.email_subscriptions",
                    "privacy.email_subscriptions_hint_html"
                ),
                group(&simple_form::render(&setting_boolean(
                    view.locale,
                    "email_subscriptions",
                    subscriptions.setting
                ))),
            )
        }
    };

    let body = format!(
        "{}\n<p class=\"lead\">{}</p>\n{}{}{}{relays}{}{}{}{}{callout}{subscriptions}\
         <div class=\"actions\">\n{}\n</div>\n",
        view.error_messages,
        t(view.locale, "privacy.hint_html"),
        section(view.locale, "privacy.reach", "privacy.reach_hint_html"),
        group(&simple_form::render(&discoverable)),
        group(&simple_form::render(&unlocked)),
        section(view.locale, "privacy.search", "privacy.search_hint_html"),
        group(&simple_form::render(&indexable)),
        group(&simple_form::render(&setting_indexable)),
        format_args!(
            "{}{}",
            section(view.locale, "privacy.privacy", "privacy.privacy_hint_html"),
            group(&simple_form::render(&show_application))
        ),
        simple_form::button("button", t(view.locale, "generic.save_changes"), "submit"),
    );

    simple_form::form_for(
        &Form {
            record: Record::Model {
                dom_class: DOM_CLASS,
                persisted_id: Some(view.account_id),
            },
            as_name: None,
            url: view.url,
            html: Vec::new(),
            authenticity_token: view.authenticity_token,
        },
        &body,
    )
}
