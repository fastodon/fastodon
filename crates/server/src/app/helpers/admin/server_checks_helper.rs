//! `Admin::ServerChecksHelper`.
//!
//! The view's `t` is ActionView's, which escapes an `_html` key's interpolations and renders a
//! missing key as a span; the serializer's is `I18n.t`, which does neither.

use serde_json::Value;

use crate::app::views::views_i18n::{i18n_t_with, t, translate, translate_html_with};
use crate::config::Routes;
use crate::error::AppResult;
use crate::models::admin_server_check::{ServerCheck, Status};
use crate::vendor::action_view::{self, AttrValue, Content};

/// `ICONS`.
pub const ICONS: [(&str, &str); 7] = [
    ("critical", "error"),
    ("warning", "warning"),
    ("suggestion", "lightbulb_circle"),
    ("error", "dangerous"),
    ("completed", "check_circle"),
    ("unprocessed", "pending"),
    ("ignored", "block"),
];

pub const ELASTICSEARCH_SCALING_URL: &str =
    "https://docs.joinmastodon.org/admin/elasticsearch/#scaling";
pub const OBJECT_STORAGE_S3_URL: &str =
    "https://docs.joinmastodon.org/admin/optional/object-storage/#S3";
pub const OBJECT_STORAGE_FS_URL: &str =
    "https://docs.joinmastodon.org/admin/optional/object-storage/#FS";

/// The icon name of `admin_server_check_icon(category)`.
pub fn icon(category: &str) -> Option<&'static str> {
    ICONS
        .iter()
        .find(|(name, _)| *name == category)
        .map(|(_, icon)| *icon)
}

fn title_key(check: &ServerCheck) -> String {
    format!(
        "admin.server_checks.checks.{}.{}.title",
        check.key,
        check.status.name()
    )
}

/// `admin_server_check_title(check)` in a view.
pub fn title(locale: &str, check: &ServerCheck) -> AppResult<String> {
    translate(locale, &title_key(check))
}

/// `admin_server_check_title(check)` in the serializer.
pub fn serialized_title(locale: &str, check: &ServerCheck) -> String {
    i18n_t_with(locale, &title_key(check), &[])
}

/// The key and the `**data` interpolations of `admin_server_check_lead`, for a pending check.
fn lead_key(check: &ServerCheck) -> (String, Vec<(String, String)>) {
    let data = check.data();
    let prefix = format!(
        "admin.server_checks.checks.{}.{}",
        check.key,
        check.status.name()
    );
    let key = match data.get("reason") {
        Some(reason) if !ruby_blank(reason) => format!("{prefix}.lead.{}_html", to_s(reason)),
        _ => format!("{prefix}.lead_html"),
    };
    let options = data
        .iter()
        .map(|(name, value)| (name.clone(), to_s(value)))
        .collect();
    (key, options)
}

fn borrowed(options: &[(String, String)]) -> Vec<(&str, &str)> {
    options
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect()
}

/// `admin_server_check_lead(check)` in a view, as HTML.
pub fn lead(locale: &str, check: &ServerCheck) -> AppResult<Option<String>> {
    if check.status == Status::Error {
        return Ok(error(check).map(|message| action_view::escape_once_html(&message)));
    }
    if check.status != Status::Pending {
        return Ok(None);
    }
    let (key, options) = lead_key(check);
    translate_html_with(locale, &key, &borrowed(&options)).map(Some)
}

/// `admin_server_check_lead(check)` in the serializer.
pub fn serialized_lead(locale: &str, check: &ServerCheck) -> Option<String> {
    if check.status == Status::Error {
        return error(check);
    }
    if check.status != Status::Pending {
        return None;
    }
    let (key, options) = lead_key(check);
    Some(i18n_t_with(locale, &key, &borrowed(&options)))
}

/// `admin_server_check_error(check)`: `check.data['error']`.
pub fn error(check: &ServerCheck) -> Option<String> {
    check
        .data()
        .get("error")
        .filter(|value| !value.is_null())
        .map(to_s)
}

/// `admin_server_check_setup_url(check)`.
pub fn setup_url(check: &ServerCheck, routes: &Routes) -> Option<String> {
    let reason = check.data_str("reason");
    match check.key.as_str() {
        "rules" => Some(routes.admin_rules_url()),
        "elastic_search" => matches!(reason.as_deref(), Some("preset_single_node" | "preset"))
            .then(|| ELASTICSEARCH_SCALING_URL.to_owned()),
        "media_privacy" => Some(
            if reason.as_deref() == Some("upload_check_privacy_error_object_storage") {
                OBJECT_STORAGE_S3_URL
            } else {
                OBJECT_STORAGE_FS_URL
            }
            .to_owned(),
        ),
        "software_version" => Some(routes.admin_software_updates_url()),
        _ => None,
    }
}

/// `admin_server_check_setup(check)`: a link to the setup URL, or nothing.
pub fn setup(locale: &str, check: &ServerCheck, routes: &Routes) -> String {
    setup_url(check, routes)
        .filter(|url| !crate::vendor::ruby_string::is_blank(url))
        .map(|url| {
            action_view::link_to(
                Some(&Content::text(t(locale, "admin.server_checks.setup.label"))),
                &url,
                &[(
                    "class".to_owned(),
                    AttrValue::List(vec!["button".to_owned()]),
                )],
            )
        })
        .unwrap_or_default()
}

/// `admin_server_check_ignore_action(check)`.
pub fn ignore_action(locale: &str, check: &ServerCheck, routes: &Routes) -> String {
    let (label, method) = if check.ignored {
        ("admin.server_checks.restore.label", "delete")
    } else {
        ("admin.server_checks.ignore.label", "post")
    };
    action_view::link_to(
        Some(&Content::text(t(locale, label))),
        &routes.admin_ignored_server_check_path(&check.key),
        &[
            ("method".to_owned(), AttrValue::str(method)),
            (
                "class".to_owned(),
                AttrValue::List(vec!["button".to_owned(), "button-secondary".to_owned()]),
            ),
        ],
    )
}

/// `value.present?` of a JSON value.
fn ruby_blank(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Bool(flag) => !flag,
        Value::String(text) => crate::vendor::ruby_string::is_blank(text),
        Value::Array(items) => items.is_empty(),
        Value::Object(entries) => entries.is_empty(),
        Value::Number(_) => false,
    }
}

/// Ruby's `to_s` of a JSON value, as I18n interpolates it.
fn to_s(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        other => inspect(other),
    }
}

/// Ruby's `inspect` of a JSON value.
fn inspect(value: &Value) -> String {
    match value {
        Value::Null => "nil".to_owned(),
        Value::Bool(flag) => flag.to_string(),
        Value::Number(number) => number.to_string(),
        Value::String(text) => crate::vendor::ruby_string::inspect(text),
        Value::Array(items) => format!(
            "[{}]",
            items.iter().map(inspect).collect::<Vec<_>>().join(", ")
        ),
        Value::Object(entries) if entries.is_empty() => "{}".to_owned(),
        Value::Object(entries) => format!(
            "{{{}}}",
            entries
                .iter()
                .map(|(name, entry)| format!(
                    "{} => {}",
                    crate::vendor::ruby_string::inspect(name),
                    inspect(entry)
                ))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn interpolated_values_use_the_ruby_string_forms() {
        assert_eq!(to_s(&json!(["push", "ingress"])), "[\"push\", \"ingress\"]");
        assert_eq!(to_s(&json!({"a": 1})), "{\"a\" => 1}");
        assert_eq!(to_s(&json!(null)), "");
        assert_eq!(to_s(&json!(7)), "7");
        assert!(ruby_blank(&json!("  ")));
        assert!(!ruby_blank(&json!("preset")));
    }

    #[test]
    fn every_category_has_an_icon() {
        for category in [
            "critical",
            "warning",
            "suggestion",
            "error",
            "completed",
            "unprocessed",
            "ignored",
        ] {
            assert!(icon(category).is_some(), "{category}");
        }
    }
}
