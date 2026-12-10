//! `admin/moderation_subscriptions`.

pub mod advisory;
pub mod edit;
pub mod form;
pub mod index;
pub mod links;
pub mod logs;
pub mod moderation_subscription;
pub mod new;
pub mod show;

use crate::app::views::views_i18n::i18n_t_with;
use crate::vendor::action_view::escape_once_html;

pub const OBJECT_NAME: &str = "moderation_subscription";

pub const DOM_CLASS: &str = "moderation_subscription";

/// The `show` and `edit` page title:
/// `I18n.t('admin.moderation_subscriptions.show.title', name: @moderation_subscription.name)`.
pub fn subscription_title(locale: &str, name: Option<&str>) -> String {
    format!(
        "{}\n",
        escape_once_html(&i18n_t_with(
            locale,
            "admin.moderation_subscriptions.show.title",
            &[("name", name.unwrap_or_default())]
        ))
    )
}

/// `= paginate collection` after the list.
pub(crate) fn pagination_line(pagination: &str) -> String {
    format!("{pagination}\n")
}
