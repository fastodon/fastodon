use serde_json::{json, Value};

use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::views_i18n::t;
use crate::config::propshaft::Assets;

pub const COUNTERS: [(&str, &str); 6] = [
    ("instance_accounts", "instance_accounts_measure"),
    ("instance_statuses", "instance_statuses_measure"),
    (
        "instance_media_attachments",
        "instance_media_attachments_measure",
    ),
    ("instance_follows", "instance_follows_measure"),
    ("instance_followers", "instance_followers_measure"),
    ("instance_reports", "instance_reports_measure"),
];

pub const DIMENSIONS: [(&str, &str); 2] = [
    ("instance_accounts", "instance_accounts_dimension"),
    ("instance_languages", "instance_languages_dimension"),
];

pub const DIMENSION_LIMIT: i64 = 8;

pub struct Dashboard<'a> {
    pub locale: &'a str,
    pub domain: &'a str,
    pub period_start_at: &'a str,
    pub period_end_at: &'a str,
    pub accounts_href: Option<&'a str>,
    pub reports_href: Option<&'a str>,
    pub assets: &'a Assets,
}

fn item(body: String) -> String {
    format!("<div class=\"dashboard__item\">\n{body}\n</div>\n")
}

pub fn render(view: &Dashboard<'_>) -> String {
    let mut items = String::new();

    for (measure, label) in COUNTERS {
        let mut props = serde_json::Map::new();
        props.insert("end_at".to_owned(), json!(view.period_end_at));
        let href = match measure {
            "instance_accounts" => view.accounts_href,
            "instance_reports" => view.reports_href,
            _ => None,
        };
        if href.is_some() || matches!(measure, "instance_accounts" | "instance_reports") {
            props.insert(
                "href".to_owned(),
                href.map(Value::from).unwrap_or(Value::Null),
            );
        }
        props.insert(
            "label".to_owned(),
            json!(t(
                view.locale,
                &format!("admin.instances.dashboard.{label}")
            )),
        );
        props.insert("measure".to_owned(), json!(measure));
        props.insert("params".to_owned(), json!({ "domain": view.domain }));
        props.insert("start_at".to_owned(), json!(view.period_start_at));
        items.push_str(&item(
            crate::app::helpers::react_component_helper::react_admin_component(
                "counter",
                &Value::Object(props),
            ),
        ));
    }

    for (dimension, label) in DIMENSIONS {
        let props = json!({
            "dimension": dimension,
            "end_at": view.period_end_at,
            "label": t(view.locale, &format!("admin.instances.dashboard.{label}")),
            "limit": DIMENSION_LIMIT,
            "params": { "domain": view.domain },
            "start_at": view.period_start_at,
        });
        items.push_str(&item(
            crate::app::helpers::react_component_helper::react_admin_component("dimension", &props),
        ));
    }

    format!(
        "<p>\n{}\n{}\n</p>\n<div class=\"dashboard\">\n{items}</div>\n",
        material_symbol(view.assets, "info"),
        t(view.locale, "admin.instances.totals_time_period_hint_html"),
    )
}
