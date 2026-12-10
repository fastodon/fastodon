//! `admin/moderation_subscriptions/shared/_links`.

use crate::app::views::views_i18n::t;
use crate::config::Routes;
use crate::vendor::action_view::escape_once_html;
use crate::vendor::simple_navigation::{render_links, Item, Request};

pub struct Links<'a> {
    pub locale: &'a str,
    pub routes: &'a Routes,
    pub current_path: &'a str,
    /// `material_symbol(icon)`.
    pub material_symbol: &'a dyn Fn(&str) -> String,
}

pub fn render(view: &Links<'_>) -> String {
    let item = |key: &'static str, icon: &str, label: &str, url: String| {
        Item::new(
            key,
            format!(
                "{}{}",
                (view.material_symbol)(icon),
                escape_once_html(t(
                    view.locale,
                    &format!("admin.moderation_subscriptions.tabs.{label}")
                ))
            ),
            Some(url),
        )
    };
    let items = vec![
        item(
            "suggestions",
            "flag",
            "suggestions",
            view.routes.admin_moderation_suggestions_path(),
        ),
        item(
            "subscriptions",
            "edit",
            "subscriptions",
            view.routes.admin_moderation_subscriptions_path(),
        ),
        item(
            "logs",
            "list",
            "logs",
            view.routes.logs_admin_moderation_subscriptions_path(),
        ),
    ];

    format!(
        "<div class=\"content__heading__tabs\">\n{}</div>\n",
        render_links(&items, &Request::new(view.current_path.to_owned()))
    )
}
