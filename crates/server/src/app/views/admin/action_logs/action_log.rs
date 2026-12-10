use crate::vendor::action_view::escape_once_html;

/// `admin/action_logs/_action_log`. The HTML fields are rendered by `Admin::ActionLogsHelper`.
pub struct ActionLog<'a> {
    /// `action_log.account.avatar.url(:original)`.
    pub avatar_url: &'a str,
    /// `action_log_title(action_log)`.
    pub title: &'a str,
    /// `t(chain_multiple_translations(action_log))`, when `recorded_changes.present?`.
    pub changes: Option<&'a str>,
    /// `action_log_subscription(action_log)`, when `moderation_subscription_id.present?`.
    pub subscription: Option<&'a str>,
    /// `action_log.created_at.iso8601`.
    pub created_at: &'a str,
}

pub fn render(view: &ActionLog<'_>) -> String {
    let changes = view
        .changes
        .map(|changes| format!("\n{changes}"))
        .unwrap_or_default();
    let subscription = view
        .subscription
        .map(|subscription| {
            format!("<div class=\"log-entry__suggestion\">\n{subscription}\n</div>\n")
        })
        .unwrap_or_default();
    format!(
        "<div class=\"log-entry\">\n<div class=\"log-entry__header\">\n\
         <div class=\"log-entry__avatar\">\n\
         <img alt=\"\" width=\"40\" height=\"40\" class=\"avatar\" src=\"{}\" />\n</div>\n\
         <div class=\"log-entry__content\">\n<div class=\"log-entry__title\">\n{}{changes}\n</div>\n\
         {subscription}<div class=\"log-entry__timestamp\">\n\
         <time class=\"formatted\" datetime=\"{}\"></time>\n</div>\n</div>\n</div>\n</div>\n",
        escape_once_html(view.avatar_url),
        view.title,
        escape_once_html(view.created_at)
    )
}
