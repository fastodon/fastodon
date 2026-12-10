//! `Admin::ModerationSuggestionsHelper`. Its `advisory_action_link` has no caller upstream and
//! is not ported.

use crate::app::views::views_i18n::translate;
use crate::error::{AppError, AppResult};
use crate::vendor::action_view::escape_once_html;

/// `ACTION_ICON_NAMES`.
pub const ACTION_ICON_NAMES: [(&str, &str); 4] = [
    ("accept", "check"),
    ("reject", "block"),
    ("limit", "do_not_disturb_on"),
    ("retract", "backspace"),
];

/// The icon of `advisory_action_icon(action)`; `fetch` raises `KeyError` for another action.
pub fn advisory_action_icon_name(action: &str) -> AppResult<&'static str> {
    ACTION_ICON_NAMES
        .iter()
        .find(|(name, _)| *name == action)
        .map(|(_, icon)| *icon)
        .ok_or_else(|| AppError::Internal(format!("KeyError: key not found: :{action}")))
}

/// `suggestion_status_badge(current_state)`.
pub fn suggestion_status_badge(locale: &str, current_state: &str) -> AppResult<Option<String>> {
    if !["accept", "limit", "reject"].contains(&current_state) {
        return Ok(None);
    }
    Ok(Some(format!(
        "<span class=\"information-badge {}\">{}</span>",
        escape_once_html(current_state),
        translate(
            locale,
            &format!("admin.moderation_suggestions.current_states.{current_state}")
        )?
    )))
}
