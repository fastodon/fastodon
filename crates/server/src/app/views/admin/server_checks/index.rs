//! `admin/server_checks/index`, with its `_category` and `_check` partials, and the dashboard's
//! pending-checks warning.

use crate::app::helpers::admin_helpers::server_checks_helper as helper;
use crate::app::views::views_i18n::{t, t_count, title};
use crate::config::Routes;
use crate::error::AppResult;
use crate::models::admin_server_check::ServerCheck;
use crate::vendor::action_view::escape_once_html;
use crate::vendor::ruby_datetime::{localized_datetime, naive_time_iso8601};

/// The categories in display order.
pub const CATEGORIES: [&str; 7] = [
    "critical",
    "warning",
    "suggestion",
    "error",
    "unprocessed",
    "completed",
    "ignored",
];

pub struct Index<'a> {
    pub locale: &'a str,
    pub routes: &'a Routes,
    pub checks: &'a [ServerCheck],
    /// `material_symbol(icon)`.
    pub material_symbol: &'a dyn Fn(&str) -> String,
}

pub fn page_title(locale: &str) -> String {
    title(locale, "admin.server_checks.title")
}

pub fn heading(locale: &str) -> String {
    format!(
        "<div class=\"heading-with-lead\">\n<h1>{}</h1>\n<p class=\"lead\">{}</p>\n</div>\n",
        escape_once_html(t(locale, "admin.server_checks.title")),
        escape_once_html(t(locale, "admin.server_checks.lead"))
    )
}

pub fn render(view: &Index<'_>) -> AppResult<String> {
    let mut categories = String::new();
    for category in CATEGORIES {
        // `@checks = checks_for(current_user).group_by(&:category)`
        let checks: Vec<&ServerCheck> = view
            .checks
            .iter()
            .filter(|check| check.category() == category)
            .collect();
        if !checks.is_empty() {
            categories.push_str(&render_category(view, category, &checks)?);
        }
    }
    Ok(format!(
        "<h2 class=\"heading-medium\">{}</h2>\n<div class=\"server-checks\">\n{categories}</div>\n",
        escape_once_html(t(view.locale, "admin.server_checks.recommendations.title"))
    ))
}

fn render_category(view: &Index<'_>, category: &str, checks: &[&ServerCheck]) -> AppResult<String> {
    let mut rendered = format!(
        "<h3 class=\"server-checks-category\">{}</h3>\n",
        escape_once_html(t(
            view.locale,
            &format!("admin.server_checks.categories.{category}.title")
        ))
    );
    for check in checks {
        rendered.push_str(&render_check(view, category, check)?);
    }
    rendered.push_str("\n<hr class=\"spacer\">\n\n");
    Ok(rendered)
}

fn render_check(view: &Index<'_>, category: &str, check: &ServerCheck) -> AppResult<String> {
    let locale = view.locale;
    let class = escape_once_html(category);
    let icon = helper::icon(category)
        .map(|icon| (view.material_symbol)(icon))
        .unwrap_or_default();
    let date = check
        .checked_at
        .map(|checked_at| {
            let label = escape_once_html(&localized_datetime(checked_at, locale));
            format!(
                "<div class=\"server-check__info__date\">\n\
                 <time class=\"formatted\" datetime=\"{}\" title=\"{label}\">{label}</time>\n\
                 </div>\n",
                naive_time_iso8601(checked_at)
            )
        })
        .unwrap_or_default();
    Ok(format!(
        "<div class=\"server-check__container {class}\">\n\
         <div class=\"server-check__icon {class}\">{icon}</div>\n\
         <div class=\"server-check__info\">\n\
         <div class=\"server-check__info__title\">{}</div>\n\
         <div class=\"server-check__info__lead\">{}</div>\n\
         {date}</div>\n\
         <div class=\"server-check__actions\">\n\
         <div class=\"server-check__ignore\">{}</div>\n\
         <div class=\"server-check__setup\">{}</div>\n\
         </div>\n\
         </div>\n",
        helper::title(locale, check)?,
        helper::lead(locale, check)?.unwrap_or_default(),
        helper::ignore_action(locale, check, view.routes),
        helper::setup(locale, check, view.routes),
    ))
}

/// The dashboard's `.flash-message.warning` for `@pending_server_checks.positive?`.
pub fn dashboard_warning(locale: &str, routes: &Routes, pending: i64) -> String {
    if pending <= 0 {
        return String::new();
    }
    let text = t_count(
        locale,
        "admin.dashboard.pending_server_checks_html",
        pending,
    )
    .replace(
        "%{url}",
        &escape_once_html(&routes.admin_server_checks_path()),
    );
    format!("<div class=\"flash-message warning\">\n{text}\n</div>\n")
}
