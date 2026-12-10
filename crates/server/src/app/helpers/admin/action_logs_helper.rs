use serde_json::Value;

use crate::app::lib::activitypub::underscore;
use crate::app::views::views_i18n::{self, t, t_with};
use crate::config::routes::Routes;
use crate::error::{AppError, AppResult};
use crate::models::account::INSTANCE_ACTOR_ID;
use crate::models::admin_action_log::ActionLog;
use crate::models::record_filters::admin_action_log::ACTION_TYPE_MAP;
use crate::vendor::action_view::{self, AttrValue, Content};
use crate::vendor::ruby_string::{is_blank, presence};

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("missing action log target id")]
    MissingTargetId,
    #[error("missing action log target type")]
    MissingTargetType,
}

fn span(class: &str, content: Option<&Content>) -> String {
    action_view::content_tag(
        "span",
        content,
        &[("class".to_owned(), AttrValue::str(class))],
    )
}

/// `action_log_title`: a log by the instance actor is an automated action, which names no
/// account. `target` is `log_target(log)`.
pub fn action_log_title(
    locale: &str,
    log: &ActionLog,
    username: &str,
    target: Option<&Content>,
) -> Result<String, Error> {
    let target_type = underscore(log.target_type.as_deref().ok_or(Error::MissingTargetType)?);
    let target = span("target", target);
    Ok(if log.account_id == INSTANCE_ACTOR_ID {
        t_with(
            locale,
            &format!(
                "admin.action_logs.automated_actions.{}_{target_type}_html",
                log.action
            ),
            &[("target", &target)],
        )
    } else {
        t_with(
            locale,
            &format!(
                "admin.action_logs.actions.{}_{target_type}_html",
                log.action
            ),
            &[
                ("name", &span("username", Some(&Content::text(username)))),
                ("target", &target),
            ],
        )
    })
}

/// `action_log_subscription`: `subscription` is the log's subscription as its id and name, or
/// `None` when it was deleted.
pub fn action_log_subscription(
    locale: &str,
    routes: &Routes,
    subscription: Option<(i64, Option<&str>)>,
) -> String {
    let subscription = match subscription {
        Some((id, name)) => link(name, &routes.admin_moderation_subscription_path(id)),
        None => Content::text(t(locale, "admin.action_logs.deleted_suggestion")),
    };
    t_with(
        locale,
        "admin.action_logs.suggested_by_html",
        &[("subscription", &span("target", Some(&subscription)))],
    )
}

/// `t(chain_multiple_translations(action_log))`, which the partial renders when
/// `recorded_changes.present?`. A tag's labels are joined and then looked up again as a key, so
/// they come out as a missing translation (and an empty join raises). Any other target gives
/// `t(nil)`, which is nothing.
pub fn recorded_changes(locale: &str, log: &ActionLog) -> AppResult<Option<String>> {
    let Some(changes) = log
        .recorded_changes
        .as_ref()
        .filter(|changes| present(changes))
    else {
        return Ok(None);
    };
    if log.target_type.as_deref() != Some("Tag") {
        return Ok(Some(String::new()));
    }
    let mut labels = Vec::new();
    for key in ["usable", "trendable", "listable"] {
        // `permutation_of_key`
        let label = match store_read(changes, key)? {
            None => continue,
            Some(true) => key.to_owned(),
            Some(false) => format!("not_{key}"),
        };
        labels.push(t(locale, &format!("admin.trends.tags.{label}")));
    }
    views_i18n::translate(locale, &labels.join("; ")).map(Some)
}

/// `present?` of a jsonb value.
fn present(value: &Value) -> bool {
    match value {
        Value::Null | Value::Bool(false) => false,
        Value::String(text) => !is_blank(text),
        Value::Array(items) => !items.is_empty(),
        Value::Object(entries) => !entries.is_empty(),
        Value::Bool(true) | Value::Number(_) => true,
    }
}

/// The `store_accessor` read of `recorded_changes[key]`, as its truthiness; `None` for nil.
fn store_read(changes: &Value, key: &str) -> AppResult<Option<bool>> {
    match changes {
        Value::Object(entries) => Ok(match entries.get(key) {
            None | Some(Value::Null) => None,
            Some(value) => Some(value != &Value::Bool(false)),
        }),
        // `String#[]` finds the key as a substring.
        Value::String(text) => Ok(text.contains(key).then_some(true)),
        other => Err(AppError::Internal(format!(
            "recorded_changes {other} cannot be read as a store"
        ))),
    }
}

fn target_id(log: &ActionLog) -> Result<i64, Error> {
    log.target_id.ok_or(Error::MissingTargetId)
}

fn link(label: Option<&str>, path: &str) -> Content {
    Content::safe(action_view::link_to(
        label.map(Content::text).as_ref(),
        path,
        &[],
    ))
}

fn truncate(value: Option<&str>) -> String {
    let value = value.unwrap_or_default();
    if value.chars().count() <= 30 {
        value.to_owned()
    } else {
        format!("{}...", value.chars().take(27).collect::<String>())
    }
}

pub fn log_target(
    log: &ActionLog,
    routes: &Routes,
    deleted_account: &str,
    unavailable_instance: &str,
) -> Result<Option<Content>, Error> {
    let rendered = match log.target_type.as_deref() {
        Some("Account") => Some(link(
            Some(presence(log.human_identifier.as_deref()).unwrap_or(deleted_account)),
            &crate::config::Routes::admin_account_path(target_id(log)?),
        )),
        Some("User") => match presence(log.route_param.as_deref()) {
            Some(route_param) => Some(link(
                log.human_identifier.as_deref(),
                &routes.admin_account_param_path(route_param),
            )),
            None => Some(Content::text(deleted_account)),
        },
        // `admin_roles_path(log.target_id)`: the id fills the collection route's format.
        Some("UserRole") => Some(link(
            log.human_identifier.as_deref(),
            &match log.target_id {
                Some(id) => format!("{}.{id}", routes.admin_roles_path()),
                None => routes.admin_roles_path(),
            },
        )),
        Some("UsernameBlock") => Some(link(
            log.human_identifier.as_deref(),
            &routes.edit_admin_username_block_path(target_id(log)?),
        )),
        Some("Report") => {
            let identifier = presence(log.human_identifier.as_deref())
                .map(str::to_owned)
                .unwrap_or_else(|| log.target_id.map(|id| id.to_string()).unwrap_or_default());
            Some(link(
                Some(&format!("#{identifier}")),
                &routes.admin_report_path(target_id(log)?),
            ))
        }
        Some("Instance" | "DomainBlock" | "DomainAllow" | "UnavailableDomain") => {
            match presence(log.human_identifier.as_deref()) {
                Some(identifier) => Some(link(
                    Some(identifier),
                    &routes.admin_instance_path(identifier),
                )),
                None => Some(Content::text(unavailable_instance)),
            }
        }
        Some("Status" | "Collection") => Some(link(
            log.human_identifier.as_deref(),
            log.permalink.as_deref().unwrap_or_default(),
        )),
        Some("AccountWarning") => Some(link(
            log.human_identifier.as_deref(),
            &routes.disputes_strike_path(target_id(log)?),
        )),
        Some("Announcement") => Some(link(
            Some(&truncate(log.human_identifier.as_deref())),
            &routes.edit_admin_announcement_path(target_id(log)?),
        )),
        Some("IpBlock" | "EmailDomainBlock" | "CustomEmoji") => {
            log.human_identifier.as_deref().map(Content::text)
        }
        Some("CanonicalEmailBlock") => Some(Content::safe(action_view::content_tag(
            "samp",
            Some(&Content::text(
                presence(log.human_identifier.as_deref())
                    .unwrap_or_default()
                    .chars()
                    .take(7)
                    .collect::<String>(),
            )),
            &[(
                "title".to_owned(),
                log.human_identifier
                    .as_deref()
                    .map(AttrValue::str)
                    .unwrap_or(AttrValue::Nil),
            )],
        ))),
        Some("Appeal") => match presence(log.route_param.as_deref()) {
            Some(route_param) => Some(link(
                log.human_identifier.as_deref(),
                &routes
                    .disputes_strike_path(route_param.parse().map_err(|_| Error::MissingTargetId)?),
            )),
            None => Some(Content::text(deleted_account)),
        },
        Some("Relay") => Some(link(
            log.human_identifier.as_deref(),
            &routes.admin_relays_path(),
        )),
        Some("Tag") => Some(link(
            log.human_identifier.as_deref(),
            &format!("/admin/tags/{}", target_id(log)?),
        )),
        Some("ModerationSubscription") => Some(link(
            log.human_identifier.as_deref(),
            &routes.admin_moderation_subscription_path(target_id(log)?),
        )),
        _ => None,
    };
    Ok(rendered)
}

pub fn sorted_action_log_types(
    mut translate: impl FnMut(&str) -> String,
) -> Vec<(String, &'static str)> {
    let mut types = ACTION_TYPE_MAP
        .iter()
        .map(|(key, _, _)| {
            (
                translate(&format!("admin.action_logs.action_types.{key}")),
                *key,
            )
        })
        .collect::<Vec<_>>();
    types.sort_by(|left, right| left.0.cmp(&right.0));
    types
}

#[cfg(test)]
mod tests {
    use chrono::DateTime;

    use super::*;

    fn log(target_type: &str) -> ActionLog {
        ActionLog {
            id: 1,
            account_id: 2,
            action: "create".to_owned(),
            created_at: DateTime::UNIX_EPOCH.naive_utc(),
            human_identifier: Some("example.com".to_owned()),
            permalink: Some("https://social.example/@alice/1".to_owned()),
            recorded_changes: None,
            recorded_changes_format: None,
            route_param: Some("42".to_owned()),
            target_id: Some(7),
            target_type: Some(target_type.to_owned()),
            updated_at: DateTime::UNIX_EPOCH.naive_utc(),
            moderation_subscription_id: None,
        }
    }

    #[test]
    fn targets_use_the_upstream_labels_and_routes() {
        let routes = Routes::new("social.example", true);
        let cases = [
            ("Account", "/admin/accounts/7"),
            ("User", "/admin/accounts/42"),
            ("UserRole", "/admin/roles.7"),
            ("UsernameBlock", "/admin/username_blocks/7/edit"),
            ("Report", "/admin/reports/7"),
            ("Instance", "/admin/instances/example.com"),
            ("Status", "https://social.example/@alice/1"),
            ("AccountWarning", "/disputes/strikes/7"),
            ("Announcement", "/admin/announcements/7/edit"),
            ("Appeal", "/disputes/strikes/42"),
            ("Relay", "/admin/relays"),
            (
                "ModerationSubscription",
                "/admin/moderation_subscriptions/7",
            ),
        ];
        for (target_type, path) in cases {
            let rendered = log_target(&log(target_type), &routes, "Deleted", "Unavailable")
                .unwrap()
                .unwrap()
                .render();
            assert!(rendered.contains(&format!("href=\"{path}\"")), "{rendered}");
        }

        let mut canonical = log("CanonicalEmailBlock");
        canonical.human_identifier = Some("123456789abcdef".to_owned());
        assert_eq!(
            log_target(&canonical, &routes, "Deleted", "Unavailable").unwrap(),
            Some(Content::safe(
                "<samp title=\"123456789abcdef\">1234567</samp>"
            ))
        );

        let mut deleted = log("User");
        deleted.route_param = None;
        assert_eq!(
            log_target(&deleted, &routes, "Deleted", "Unavailable").unwrap(),
            Some(Content::text("Deleted"))
        );
    }

    #[test]
    fn action_types_are_translated_then_sorted() {
        let types = sorted_action_log_types(|key| key.rsplit('.').next().unwrap().to_owned());
        assert_eq!(types.len(), ACTION_TYPE_MAP.len());
        assert!(types.windows(2).all(|pair| pair[0].0 <= pair[1].0));
    }
}
