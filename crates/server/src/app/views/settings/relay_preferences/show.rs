//! `settings/relay_preferences/show`: the relays that need a user's opt-in before their public
//! posts are shared with them.

use crate::app::views::views_i18n::{t, t_with, title};
use crate::vendor::action_view::{escape_once_html, AttrValue};
use crate::vendor::simple_form::{self, Form, Record};

/// `Form::RelayPreferencesBatch`'s param key and DOM class.
pub const OBJECT_NAME: &str = "form_relay_preferences_batch";

pub struct RelayRow<'a> {
    pub id: i64,
    pub display_name: &'a str,
    /// The relay actor's bio, already formatted by `account_bio_format`.
    pub bio_html: &'a str,
    pub enabled: bool,
}

pub struct Show<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub site_hostname: &'a str,
    pub relays: &'a [RelayRow<'a>],
}

pub fn page_title(locale: &str) -> String {
    title(locale, "relay_preferences.title")
}

pub fn heading(locale: &str) -> String {
    format!(
        "<h1>{}</h1>\n",
        escape_once_html(t(locale, "relay_preferences.title"))
    )
}

/// `f.check_box :relay_ids, { multiple: true }, relay.id`: the unchecked value `0` rides along in a
/// hidden field, which the batch form discards.
fn check_box(id: i64, checked: bool) -> String {
    format!(
        "<input name=\"{OBJECT_NAME}[relay_ids][]\" type=\"hidden\" value=\"0\" />\
         <input type=\"checkbox\" value=\"{id}\"{} name=\"{OBJECT_NAME}[relay_ids][]\" \
         id=\"{OBJECT_NAME}_relay_ids_{id}\" />",
        if checked { " checked=\"checked\"" } else { "" }
    )
}

fn row(locale: &str, relay: &RelayRow<'_>) -> String {
    format!(
        "<tr>\n<td>\n<bdi>\n<strong>{}</strong>\n</bdi>\n<br>\n{}\n</td>\n\
         <td class=\"valign-middle\">\n<label>\n{}\n{}\n</label>\n</td>\n</tr>\n",
        escape_once_html(relay.display_name),
        relay.bio_html,
        check_box(relay.id, relay.enabled),
        escape_once_html(t(locale, "relay_preferences.opt_in"))
    )
}

pub fn render(view: &Show<'_>) -> String {
    let rows: String = view
        .relays
        .iter()
        .map(|relay| row(view.locale, relay))
        .collect();
    let body = format!(
        "<p class=\"lead\">{}</p>\n<div class=\"table-wrapper\">\n<table class=\"table\">\n\
         <thead>\n<tr>\n<th>{}</th>\n<th></th>\n</tr>\n</thead>\n<tbody>\n{rows}</tbody>\n</table>\n</div>\n\
         <div class=\"actions\">\n{}\n</div>\n",
        t_with(
            view.locale,
            "relay_preferences.explanation_html",
            &[("domain", &escape_once_html(view.site_hostname))]
        ),
        escape_once_html(t(view.locale, "relay_preferences.relay")),
        simple_form::button("button", t(view.locale, "generic.save_changes"), "submit"),
    );

    simple_form::form_for(
        &Form {
            record: Record::Model {
                dom_class: OBJECT_NAME,
                persisted_id: None,
            },
            as_name: None,
            url: view.url,
            html: vec![("method".to_owned(), AttrValue::str("put"))],
            authenticity_token: view.authenticity_token,
        },
        &body,
    )
}
