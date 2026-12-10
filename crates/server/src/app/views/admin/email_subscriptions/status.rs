use crate::app::views::views_i18n::t;
use crate::vendor::action_view::escape_once_html;

pub fn render(locale: &str, can_manage: bool, enabled: bool) -> String {
    let (class, key) = if can_manage && enabled {
        ("positive", "email_subscriptions.active")
    } else if can_manage && !enabled {
        ("negative", "email_subscriptions.disabled")
    } else if enabled && !can_manage {
        ("negative", "email_subscriptions.no_access")
    } else {
        ("negative", "email_subscriptions.inactive")
    };

    format!(
        "<span class=\"status-badge {class}\">{}</span>\n",
        escape_once_html(t(locale, key))
    )
}
