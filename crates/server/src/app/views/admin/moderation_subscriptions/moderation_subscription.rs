//! `admin/moderation_subscriptions/_moderation_subscription`.

use crate::app::helpers::admin_helpers::content_policies_helper::moderation_subscription_policy_list;
use crate::app::helpers::admin_helpers::moderation_subscriptions_helper::moderation_subscription_badge;
use crate::app::views::views_i18n::i18n_t_with;
use crate::config::Routes;
use crate::models::moderation_subscription::ModerationSubscription;
use crate::vendor::action_view::escape_once_html;

pub fn render(locale: &str, routes: &Routes, subscription: &ModerationSubscription) -> String {
    let policies = moderation_subscription_policy_list(
        subscription.apply_automatically,
        subscription.preserve_relationships,
        subscription.retract_automatically,
        |key| i18n_t_with(locale, key, &[]),
    );
    format!(
        "<div class=\"applications-list__item\">\n\
         <a class=\"announcements-list__item__title\" href=\"{}\">{}\n{}\n</a>\
         <div class=\"announcements-list__item__permissions\">\n\
         <div class=\"announcements-list__item__meta\">\n{}\n</div>\n\
         <div class=\"announcements-list__item__meta\">\n{}\n</div>\n</div>\n</div>\n",
        escape_once_html(&routes.admin_moderation_subscription_path(subscription.id)),
        escape_once_html(subscription.name.as_deref().unwrap_or_default()),
        moderation_subscription_badge(locale, subscription.list_action_name()).unwrap_or_default(),
        escape_once_html(&subscription.url),
        escape_once_html(&policies)
    )
}
