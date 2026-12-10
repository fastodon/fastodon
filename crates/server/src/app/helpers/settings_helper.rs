use chrono::{DateTime, Offset, TimeZone, Utc};

use crate::app::helpers::accounts_helper::{self, HtmlOutput};
use crate::app::lib::activitypub::tag_manager::{AccountRef, Target, Uris};
use crate::config::routes::Routes;
use crate::models::account::AccountRow;
use crate::models::concerns::browser_detection::Detection;
use crate::models::user_settings::UserSettings;
use crate::support::paperclip::attachment::Options as PaperclipOptions;
use crate::vendor::action_view::{self, AttrValue, Content};

/// `I18n.t("#{scope}.#{value}", default: value)`.
pub fn translate_or(locale: &str, scope: &str, value: &str) -> String {
    let translated = crate::app::views::views_i18n::t(locale, &format!("{scope}.{value}"));
    if translated.is_empty() {
        value.to_owned()
    } else {
        translated.to_owned()
    }
}

/// `SettingsHelper#themes_select_collection`: each theme's label and name, with the
/// `data-colors` option attribute holding the JSON of its `available_theme_colors` labels.
/// `themes` is `Themes.instance.names`, each with its `available_theme_colors`.
pub fn themes_select_collection(
    locale: &str,
    themes: &[(String, Vec<String>)],
) -> (Vec<(String, String)>, Vec<Vec<(String, AttrValue)>>) {
    let collection = themes
        .iter()
        .map(|(name, _)| (translate_or(locale, "themes", name), name.clone()))
        .collect();
    let option_html = themes
        .iter()
        .map(|(_, colors)| {
            let colors: serde_json::Map<String, serde_json::Value> = colors
                .iter()
                .map(|color| {
                    (
                        color.clone(),
                        serde_json::Value::String(translate_or(locale, "color_theme", color)),
                    )
                })
                .collect();
            vec![(
                "data-colors".to_owned(),
                AttrValue::str(crate::vendor::active_support_json::encode(
                    &serde_json::Value::Object(colors),
                )),
            )]
        })
        .collect();
    (collection, option_html)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FeaturedTag<'a> {
    pub name: &'a str,
    pub display_name: &'a str,
}

pub fn filterable_languages() -> Vec<String> {
    let keys = super::languages_helper::supported_locales()
        .iter()
        .map(|(key, _)| key.as_str())
        .collect::<Vec<_>>();
    super::languages_helper::sorted_locale_keys(&keys)
        .into_iter()
        .map(str::to_owned)
        .collect()
}

pub fn ui_languages(available_locales: &[&str]) -> Vec<String> {
    super::languages_helper::sorted_locale_keys(available_locales)
        .into_iter()
        .map(str::to_owned)
        .collect()
}

fn featured_tag_link(tag: FeaturedTag<'_>, routes: &Routes) -> String {
    action_view::link_to(
        Some(&Content::text(format!("#{}", tag.display_name))),
        &routes.settings_featured_tags_path(Some(tag.name)),
        &[("method".to_owned(), AttrValue::str("post"))],
    )
}

pub fn featured_tags_hint(tags: &[FeaturedTag<'_>], hint: &str, routes: &Routes) -> Option<String> {
    if tags.is_empty() {
        return None;
    }
    let links = tags
        .iter()
        .copied()
        .map(|tag| Content::safe(featured_tag_link(tag, routes)))
        .collect::<Vec<_>>();
    Some(action_view::safe_join(
        &[
            Content::text(hint),
            Content::safe(action_view::safe_join(&links, ", ")),
        ],
        " ",
    ))
}

pub fn user_settings_collection(settings: &UserSettings, value: &str) -> Vec<String> {
    settings
        .definition_for(value)
        .and_then(|definition| definition.allowed.clone())
        .unwrap_or_default()
}

fn image_tag(source: &str, attributes: &[(&str, &str)], size: Option<u32>) -> String {
    let mut rendered = attributes
        .iter()
        .map(|(key, value)| format!(" {key}=\"{}\"", action_view::escape_once_html(value)))
        .collect::<String>();
    rendered.push_str(&format!(
        " src=\"{}\"",
        action_view::escape_once_html(source)
    ));
    if let Some(size) = size {
        rendered.push_str(&format!(" width=\"{size}\" height=\"{size}\""));
    }
    format!("<img{rendered} />")
}

pub fn author_attribution_name(
    account: Option<&AccountRow>,
    paperclip: &PaperclipOptions,
    routes: &Routes,
    render_custom_emojis: impl FnOnce(&str) -> String,
) -> Option<String> {
    let account = account?;
    let avatar = image_tag(
        &account.avatar_original_url(paperclip),
        &[("class", "account__avatar"), ("alt", "")],
        Some(16),
    );
    let display = accounts_helper::display_name(
        Some(account.display_name.as_str()),
        &account.username,
        true,
        render_custom_emojis,
    );
    let display = match display {
        HtmlOutput {
            text,
            html_safe: true,
        } => Content::safe(text),
        HtmlOutput { text, .. } => Content::text(text),
    };
    Some(author_attribution_html(
        &avatar,
        display,
        &routes.root_url(),
    ))
}

fn author_attribution_html(avatar: &str, display: Content, root_url: &str) -> String {
    let bdi = action_view::content_tag("bdi", Some(&display), &[]);
    let body = action_view::safe_join(&[Content::safe(avatar), Content::safe(bdi)], "");
    action_view::link_to(
        Some(&Content::safe(body)),
        root_url,
        &[(
            "class".to_owned(),
            AttrValue::str("story__details__shared__author-link"),
        )],
    )
}

pub fn session_device_icon(detection: &Detection) -> &'static str {
    if detection.mobile() {
        "smartphone"
    } else if detection.tablet() {
        "tablet"
    } else {
        "desktop_mac"
    }
}

pub fn compact_account_link_to(
    account: Option<&AccountRow>,
    paperclip: &PaperclipOptions,
    tag_manager: &Uris,
) -> Option<String> {
    let account = account?;
    let target = Target::Account(AccountRef {
        id: account.id,
        username: account.username.clone(),
        local: account.is_local(),
        instance_actor: account.is_instance_actor(),
        numeric_ap_id: account.is_numeric_ap_id(),
        uri: Some(account.uri.clone()),
        url: account.url.clone(),
        followers_url: Some(account.followers_url.clone()),
    });
    let path = tag_manager.url_for(&target)?;
    let avatar = image_tag(
        &account.avatar_original_url(paperclip),
        &[
            ("width", "15"),
            ("height", "15"),
            ("alt", ""),
            ("class", "avatar"),
        ],
        None,
    );
    let acct = account.acct();
    let username = action_view::content_tag(
        "span",
        Some(&Content::text(&acct)),
        &[("class".to_owned(), AttrValue::str("username"))],
    );
    Some(compact_account_html(&avatar, &username, &acct, &path))
}

fn compact_account_html(avatar: &str, username: &str, acct: &str, path: &str) -> String {
    let body = action_view::safe_join(&[Content::safe(avatar), Content::safe(username)], " ");
    action_view::link_to(
        Some(&Content::safe(body)),
        path,
        &[
            ("class".to_owned(), AttrValue::str("name-tag")),
            ("title".to_owned(), AttrValue::str(acct)),
        ],
    )
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown time zone {0}")]
pub struct TimeZoneError(String);

pub fn time_zone_identifier(name: &str) -> Option<&'static str> {
    super::settings_helper_data::TIME_ZONES
        .iter()
        .find_map(|(candidate, identifier)| (*candidate == name).then_some(*identifier))
}

pub fn time_zone_options_at(
    now: DateTime<Utc>,
) -> Result<Vec<(String, &'static str)>, TimeZoneError> {
    super::settings_helper_data::TIME_ZONES
        .iter()
        .map(|&(name, identifier)| {
            let zone: chrono_tz::Tz = identifier
                .parse()
                .map_err(|_| TimeZoneError(identifier.to_owned()))?;
            let seconds = zone
                .offset_from_utc_datetime(&now.naive_utc())
                .fix()
                .local_minus_utc();
            let sign = if seconds < 0 { '-' } else { '+' };
            let absolute = seconds.abs();
            let offset = format!("{sign}{:02}:{:02}", absolute / 3600, absolute % 3600 / 60);
            Ok((format!("(GMT{offset}) {name}"), identifier))
        })
        .collect()
}

pub fn time_zone_options() -> Result<Vec<(String, &'static str)>, TimeZoneError> {
    time_zone_options_at(Utc::now())
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    #[test]
    fn settings_values_and_view_fragments_match_rails() {
        assert_eq!(filterable_languages().len(), 214);
        assert_eq!(ui_languages(&["fr", "en", "ja"]), ["en", "fr", "ja"]);

        let routes = Routes::new("social.example", true);
        let tags = [
            FeaturedTag {
                name: "rust lang",
                display_name: "Rust & Ferris",
            },
            FeaturedTag {
                name: "mastodon",
                display_name: "Mastodon",
            },
        ];
        assert_eq!(
            featured_tags_hint(&tags, "Recently used:", &routes),
            Some("Recently used: <a rel=\"nofollow\" data-method=\"post\" href=\"/settings/featured_tags?featured_tag%5Bname%5D=rust+lang\">#Rust &amp; Ferris</a>, <a rel=\"nofollow\" data-method=\"post\" href=\"/settings/featured_tags?featured_tag%5Bname%5D=mastodon\">#Mastodon</a>".to_owned())
        );
        assert_eq!(featured_tags_hint(&[], "Recently used:", &routes), None);

        let settings = UserSettings::new("default", false);
        assert_eq!(
            user_settings_collection(&settings, "web.color_scheme"),
            ["auto", "light", "dark"]
        );
        assert!(user_settings_collection(&settings, "missing").is_empty());

        assert_eq!(
            session_device_icon(&Detection::new(Some("Mozilla/5.0 (iPhone)")).unwrap()),
            "smartphone"
        );
        assert_eq!(
            session_device_icon(&Detection::new(Some("Mozilla/5.0 (iPad)")).unwrap()),
            "tablet"
        );
        assert_eq!(
            session_device_icon(&Detection::new(Some("Mozilla/5.0 (X11; Linux)")).unwrap()),
            "desktop_mac"
        );

        assert_eq!(
            author_attribution_html(
                "<img class=\"account__avatar\" alt=\"\" src=\"/avatar.png\" width=\"16\" height=\"16\" />",
                Content::safe("Alice &amp; Bob"),
                "https://social.example/"
            ),
            "<a class=\"story__details__shared__author-link\" href=\"https://social.example/\"><img class=\"account__avatar\" alt=\"\" src=\"/avatar.png\" width=\"16\" height=\"16\" /><bdi>Alice &amp; Bob</bdi></a>"
        );
        assert_eq!(
            compact_account_html(
                "<img width=\"15\" height=\"15\" alt=\"\" class=\"avatar\" src=\"/avatar.png\" />",
                "<span class=\"username\">alice@example.com</span>",
                "alice@example.com",
                "/@alice@example.com"
            ),
            "<a class=\"name-tag\" title=\"alice@example.com\" href=\"/@alice@example.com\"><img width=\"15\" height=\"15\" alt=\"\" class=\"avatar\" src=\"/avatar.png\" /> <span class=\"username\">alice@example.com</span></a>"
        );

        let now = Utc.with_ymd_and_hms(2026, 8, 2, 0, 0, 0).unwrap();
        let zones = time_zone_options_at(now).unwrap();
        assert_eq!(zones.len(), 152);
        assert_eq!(
            zones.iter().find(|(_, id)| *id == "Asia/Taipei").unwrap(),
            &("(GMT+08:00) Taipei".to_owned(), "Asia/Taipei")
        );
        assert_eq!(
            zones
                .iter()
                .find(|(label, _)| label.ends_with("Eastern Time (US & Canada)"))
                .unwrap(),
            &(
                "(GMT-04:00) Eastern Time (US & Canada)".to_owned(),
                "America/New_York"
            )
        );
    }
}
