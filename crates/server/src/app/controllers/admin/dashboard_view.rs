use serde_json::{json, Value};

use crate::app::controllers::admin::dashboard_controller::Dashboard;
use crate::app::controllers::application_controller::Web;
use crate::app::helpers::admin_helpers::dashboard_helper;
use crate::app::helpers::react_component_helper::react_admin_component;
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::views_i18n::{t, t_count};
use crate::config::Routes;
use crate::error::AppResult;
use crate::models::user_role::Privilege;
use crate::vendor::action_view;
use crate::AppState;

pub async fn render(
    state: &AppState,
    web: &mut Web,
    dashboard: &Dashboard,
) -> AppResult<page::Rendered> {
    let current = crate::app::controllers::admin::base_controller::current_user(web)?.clone();
    let routes = &web.routes.clone();
    let locale = web.locale();
    let locale = locale.as_str();
    let start = dashboard.time_period.start_at.to_string();
    let end = dashboard.time_period.end_at.to_string();
    let users = current
        .role
        .has(Privilege::ManageUsers, current.everyone_permissions)
        .then(|| routes.admin_accounts_filtered_path("origin", "local"));
    let reports = current
        .role
        .has(Privilege::ManageReports, current.everyone_permissions);
    let mut items = String::new();
    items.push_str(&component_item(
        "counter",
        json!({"end_at": end, "href": users, "label": t(locale, "admin.dashboard.new_users"), "measure": "new_users", "start_at": start}),
        "dashboard__item",
    ));
    items.push_str(&component_item(
        "counter",
        json!({"end_at": end, "href": users, "label": t(locale, "admin.dashboard.active_users"), "measure": "active_users", "start_at": start}),
        "dashboard__item",
    ));
    items.push_str(&component_item(
        "counter",
        json!({"end_at": end, "label": t(locale, "admin.dashboard.interactions"), "measure": "interactions", "start_at": start}),
        "dashboard__item",
    ));
    items.push_str(&component_item(
        "counter",
        json!({"end_at": end, "href": reports.then(|| routes.admin_reports_path()), "label": t(locale, "admin.dashboard.opened_reports"), "measure": "opened_reports", "start_at": start}),
        "dashboard__item",
    ));
    items.push_str(&component_item(
        "counter",
        json!({"end_at": end, "href": reports.then(|| routes.admin_reports_filtered_path("resolved", "1")), "label": t(locale, "admin.dashboard.resolved_reports"), "measure": "resolved_reports", "start_at": start}),
        "dashboard__item",
    ));
    items.push_str(&quick_access(state, dashboard, routes, locale));
    for (dimension, key, limit) in [
        ("sources", "admin.dashboard.sources", 8),
        ("languages", "admin.dashboard.top_languages", 8),
        ("servers", "admin.dashboard.top_servers", 8),
    ] {
        items.push_str(&component_item(
            "dimension",
            json!({"dimension": dimension, "end_at": end, "label": t(locale, key), "limit": limit, "start_at": start}),
            "dashboard__item",
        ));
    }
    items.push_str(&component_item(
        "retention",
        json!({"end_at": end, "frequency": "month", "start_at": six_months_before(dashboard.time_period.end_at).to_string()}),
        "dashboard__item dashboard__item--span-double-column",
    ));
    items.push_str(&component_item(
        "trends",
        json!({"limit": 7}),
        "dashboard__item dashboard__item--span-double-row",
    ));
    for (dimension, key, limit) in [
        ("software_versions", "admin.dashboard.software", 4),
        ("space_usage", "admin.dashboard.space", 3),
    ] {
        items.push_str(&component_item(
            "dimension",
            json!({"dimension": dimension, "end_at": end, "label": t(locale, key), "limit": limit, "start_at": start}),
            "dashboard__item",
        ));
    }
    let checks = crate::app::views::admin::server_checks::index::dashboard_warning(
        locale,
        routes,
        dashboard.pending_server_checks,
    );
    let heading_actions = dashboard_helper::date_range(
        dashboard.time_period.start_at.and_hms_opt(0, 0, 0).unwrap(),
        dashboard.time_period.end_at.and_hms_opt(0, 0, 0).unwrap(),
        locale,
    );
    let dashboard_body = format!("{checks}<div class=\"dashboard\">{items}</div>");
    let current_path = routes.admin_dashboard_path();
    admin_page::render(
        state,
        web,
        locale,
        &AdminPage {
            page_title: t(locale, "admin.dashboard.title"),
            heading: None,
            heading_actions: Some(&heading_actions),
            body: &dashboard_body,
            current_path,
        },
    )
    .await
}

fn component_item(name: &str, props: Value, class: &str) -> String {
    format!(
        "<div class=\"{}\">{}</div>",
        action_view::escape_once_html(class),
        react_admin_component(name, &props)
    )
}

fn quick_access(state: &AppState, dashboard: &Dashboard, routes: &Routes, locale: &str) -> String {
    let links = [
        (
            routes.admin_reports_path(),
            t_count(
                locale,
                "admin.dashboard.pending_reports_html",
                dashboard.pending.reports,
            ),
        ),
        (
            routes.admin_accounts_filtered_path("status", "pending"),
            t_count(
                locale,
                "admin.dashboard.pending_users_html",
                dashboard.pending.users,
            ),
        ),
        (
            routes.admin_trends_tags_filtered_path("pending_review"),
            t_count(
                locale,
                "admin.dashboard.pending_tags_html",
                dashboard.pending.tags,
            ),
        ),
        (
            routes.admin_disputes_appeals_filtered_path("pending"),
            t_count(
                locale,
                "admin.dashboard.pending_appeals_html",
                dashboard.pending.appeals,
            ),
        ),
    ]
    .into_iter()
    .map(|(href, label)| {
        format!(
            "<a class=\"dashboard__quick-access\" href=\"{}\"><span>{label}</span>{}</a>",
            action_view::escape_once_html(&href),
            crate::app::helpers::application_helper::material_symbol(
                &state.web.assets,
                "chevron_right"
            )
        )
    })
    .collect::<String>();
    format!("<div class=\"dashboard__item\">{links}</div>")
}

fn six_months_before(date: chrono::NaiveDate) -> chrono::NaiveDate {
    let month = i64::from(date.year()) * 12 + i64::from(date.month0()) - 6;
    let year = month.div_euclid(12) as i32;
    let month = month.rem_euclid(12) as u32 + 1;
    let last = last_day(year, month);
    chrono::NaiveDate::from_ymd_opt(year, month, date.day().min(last)).unwrap_or(date)
}

fn last_day(year: i32, month: u32) -> u32 {
    use chrono::Datelike;

    let next = if month == 12 {
        chrono::NaiveDate::from_ymd_opt(year + 1, 1, 1)
    } else {
        chrono::NaiveDate::from_ymd_opt(year, month + 1, 1)
    };
    next.and_then(|date| date.pred_opt())
        .map(|date| date.day())
        .unwrap_or(28)
}

use chrono::Datelike;
