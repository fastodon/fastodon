//! `admin/moderation_suggestions/_moderation_suggestion_target`.

use crate::app::helpers::admin_helpers::filter_helper::table_link_to_icon;
use crate::app::helpers::admin_helpers::moderation_suggestions_helper::suggestion_status_badge;
use crate::app::views::views_i18n::t;
use crate::config::Routes;
use crate::error::AppResult;
use crate::vendor::action_view::escape_once_html;

pub struct Target<'a> {
    pub locale: &'a str,
    pub routes: &'a Routes,
    pub target_key: &'a str,
    /// `current_state_by_target[[target_type, target_key]]`.
    pub current_state: &'a str,
    /// The id of `suggestions.first`, which the dismiss link names.
    pub first_suggestion_id: i64,
    /// `material_symbol(icon)`.
    pub material_symbol: &'a dyn Fn(&str) -> String,
    /// The rendered `_moderation_suggestions` partial.
    pub suggestions: &'a str,
}

pub fn render(view: &Target<'_>) -> AppResult<String> {
    let badge = suggestion_status_badge(view.locale, view.current_state)?.unwrap_or_default();
    let dismiss = table_link_to_icon(
        &(view.material_symbol)("close"),
        t(view.locale, "admin.moderation_suggestions.dismiss"),
        &view
            .routes
            .admin_moderation_suggestion_path(view.first_suggestion_id),
        &[("method", "delete")],
    );
    Ok(format!(
        "<div class=\"applications-list__item\">\n\
         <a class=\"announcements-list__item__title\" href=\"{}\">{}\n{badge}\n</a>\
         <div class=\"announcements-list__item__action-bar\">\n\
         <div class=\"announcements-list__item__meta\">\n{}\n</div>\n\
         <div class=\"announcements-list__item__actions\">\n{dismiss}\n</div>\n</div>\n{}\n</div>\n",
        escape_once_html(&view.routes.admin_instance_path(view.target_key)),
        escape_once_html(view.target_key),
        escape_once_html(t(view.locale, "admin.moderation_suggestions.description")),
        view.suggestions
    ))
}
