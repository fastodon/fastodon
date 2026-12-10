//! `Admin::ModerationSubscriptionsHelper`.

use crate::app::views::views_i18n::{t, translate};
use crate::error::AppResult;
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};

fn label_with_hint(locale: &str, scope: &str, kind: &str) -> AppResult<String> {
    Ok(format!(
        "{}{}",
        translate(
            locale,
            &format!("admin.moderation_subscriptions.{scope}.{kind}")
        )?,
        action_view::content_tag(
            "span",
            Some(&Content::safe(translate(
                locale,
                &format!("admin.moderation_subscriptions.{scope}_hint.{kind}")
            )?)),
            &[("class".to_owned(), AttrValue::str("hint"))],
        )
    ))
}

/// `moderation_subscription_action_label(type)`.
pub fn moderation_subscription_action_label(locale: &str, kind: &str) -> AppResult<String> {
    label_with_hint(locale, "list_actions", kind)
}

/// `moderation_subscription_apply_conditions_label(type)`.
pub fn moderation_subscription_apply_conditions_label(
    locale: &str,
    kind: &str,
) -> AppResult<String> {
    label_with_hint(locale, "apply_conditions", kind)
}

/// `moderation_subscription_badge(subscription)`.
pub fn moderation_subscription_badge(locale: &str, list_action: Option<&str>) -> Option<String> {
    let action = list_action.unwrap_or("default");
    if !["accept", "reject", "default"].contains(&action) {
        return None;
    }
    Some(format!(
        "<span class=\"information-badge {}\">{}</span>",
        escape_once_html(action),
        escape_once_html(t(
            locale,
            &format!("admin.moderation_subscriptions.list_actions_short.{action}")
        ))
    ))
}
