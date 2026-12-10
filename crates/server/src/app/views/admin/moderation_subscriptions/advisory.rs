//! `admin/moderation_subscriptions/_advisory`.

use crate::app::views::views_i18n::{translate_raw, translate_with};
use crate::config::Routes;
use crate::error::AppResult;
use crate::models::moderation_subscription_advisory::Advisory;
use crate::vendor::action_view::escape_once_html;

pub fn render(locale: &str, routes: &Routes, advisory: &Advisory) -> AppResult<String> {
    // `advisory.action` of a value the enum does not know reads as nil.
    let action = translate_raw(
        locale,
        &format!(
            "admin.moderation_subscriptions.advisory_actions.{}",
            advisory.action_name().unwrap_or_default()
        ),
    )?;
    let label = translate_with(
        locale,
        "admin.moderation_subscriptions.advisory_action",
        &[("action", &action)],
    )?;
    Ok(format!(
        "<div class=\"directory__tag\">\n<a href=\"{}\"><h4>\n{}\n<small>{label}</small>\n</h4>\n</a></div>\n",
        escape_once_html(&routes.admin_instance_path(&advisory.target_key)),
        escape_once_html(&advisory.target_key)
    ))
}
