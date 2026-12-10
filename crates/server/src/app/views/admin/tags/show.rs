use serde_json::json;

use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::admin::tags::{DOM_CLASS, OBJECT_NAME};
use crate::app::views::views_i18n::t;
use crate::config::propshaft::Assets;
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};
use crate::vendor::simple_form::{self, Form, Input, Kind, Record};

pub struct Show<'a> {
    pub locale: &'a str,
    pub tag_id: i64,
    pub formatted_name: &'a str,
    pub display_name: Option<&'a str>,
    pub usable: bool,
    pub trendable: bool,
    pub listable: bool,
    pub tag_path: &'a str,
    pub tag_url: &'a str,
    pub start_at: &'a str,
    pub end_at: &'a str,
    pub dashboard: bool,
    pub assets: &'a Assets,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub error_messages: &'a str,
    pub errors: &'a dyn Fn(&str) -> Vec<String>,
    /// The rendered `admin/action_logs/_action_log` partials of the latest five logs.
    pub action_logs: &'a [String],
    /// `admin_action_logs_path(target_tag: @tag.formatted_name)`.
    pub action_logs_path: &'a str,
}

pub fn page_title(formatted_name: &str) -> String {
    format!("{}\n", escape_once_html(formatted_name))
}

pub fn heading_actions(locale: &str, dashboard: bool, date_range: &str, tag_url: &str) -> String {
    let period = if dashboard {
        format!(
            "<div class=\"time-period\">\n{}\n</div>\n",
            escape_once_html(date_range)
        )
    } else {
        String::new()
    };
    let link = action_view::link_to(
        Some(&Content::text(t(locale, "admin.tags.open"))),
        tag_url,
        &[
            ("class".to_owned(), AttrValue::str("button")),
            ("target".to_owned(), AttrValue::str("_blank")),
            ("rel".to_owned(), AttrValue::str("noopener")),
        ],
    );
    format!("{period}{link}\n")
}

fn item(body: String) -> String {
    format!("<div class=\"dashboard__item\">\n{body}\n</div>\n")
}

fn quick_access(label: &str, symbol: &str, positive: bool, path: &str) -> String {
    let class = if positive {
        "dashboard__quick-access positive"
    } else {
        "dashboard__quick-access negative"
    };
    action_view::link_to(
        Some(&Content::safe(format!(
            "<span>{}</span>\n{symbol}\n",
            escape_once_html(label)
        ))),
        path,
        &[("class".to_owned(), AttrValue::str(class))],
    )
}

fn dashboard(view: &Show<'_>) -> String {
    let mut items = String::new();
    items.push_str(&item(
        crate::app::helpers::react_component_helper::react_admin_component(
            "counter",
            &json!({
                "end_at": view.end_at,
                "href": view.tag_url,
                "label": t(view.locale, "admin.trends.tags.dashboard.tag_accounts_measure"),
                "measure": "tag_accounts",
                "params": {"id": view.tag_id},
                "rel": "noopener",
                "start_at": view.start_at,
                "target": "_blank"
            }),
        ),
    ));
    for (label_key, measure) in [
        ("admin.trends.tags.dashboard.tag_uses_measure", "tag_uses"),
        (
            "admin.trends.tags.dashboard.tag_servers_measure",
            "tag_servers",
        ),
    ] {
        items.push_str(&item(
            crate::app::helpers::react_component_helper::react_admin_component(
                "counter",
                &json!({
                    "end_at": view.end_at,
                    "label": t(view.locale, label_key),
                    "measure": measure,
                    "params": {"id": view.tag_id},
                    "start_at": view.start_at
                }),
            ),
        ));
    }
    for (dimension, label_key) in [
        (
            "tag_servers",
            "admin.trends.tags.dashboard.tag_servers_dimension",
        ),
        (
            "tag_languages",
            "admin.trends.tags.dashboard.tag_languages_dimension",
        ),
    ] {
        items.push_str(&item(
            crate::app::helpers::react_component_helper::react_admin_component(
                "dimension",
                &json!({
                    "dimension": dimension,
                    "end_at": view.end_at,
                    "label": t(view.locale, label_key),
                    "limit": 8,
                    "params": {"id": view.tag_id},
                    "start_at": view.start_at
                }),
            ),
        ));
    }

    let flags = [
        (
            view.usable,
            "admin.trends.tags.usable",
            "admin.trends.tags.not_usable",
        ),
        (
            view.trendable,
            "admin.trends.tags.trendable",
            "admin.trends.tags.not_trendable",
        ),
        (
            view.listable,
            "admin.trends.tags.listable",
            "admin.trends.tags.not_listable",
        ),
    ];
    let quick: String = flags
        .iter()
        .map(|(flag, positive_key, negative_key)| {
            let (label, icon) = if *flag {
                (t(view.locale, positive_key), "check")
            } else {
                (t(view.locale, negative_key), "lock")
            };
            quick_access(
                label,
                &material_symbol(view.assets, icon),
                *flag,
                view.tag_path,
            )
        })
        .collect();
    items.push_str(&format!("<div class=\"dashboard__item\">\n{quick}</div>\n"));

    format!("<div class=\"dashboard\">\n{items}</div>\n<hr class=\"spacer\">\n")
}

pub fn render(view: &Show<'_>) -> String {
    let mut display_name = Input::new(
        OBJECT_NAME,
        "display_name",
        Kind::String,
        "with_block_label",
    );
    display_name.label = simple_form::translate_from_namespace(
        view.locale,
        "labels",
        &[OBJECT_NAME],
        None,
        "display_name",
    )
    .map(str::to_owned);
    display_name.hint = simple_form::translate_from_namespace(
        view.locale,
        "hints",
        &[OBJECT_NAME],
        None,
        "display_name",
    )
    .map(str::to_owned);
    display_name.value = view.display_name.map(str::to_owned);
    display_name.errors = (view.errors)("display_name");

    let boolean = |attribute: &str, checked: bool| {
        let mut input = Input::new(OBJECT_NAME, attribute, Kind::Boolean, "with_label");
        input.label = simple_form::translate_from_namespace(
            view.locale,
            "labels",
            &[OBJECT_NAME],
            None,
            attribute,
        )
        .map(str::to_owned);
        input.hint = simple_form::translate_from_namespace(
            view.locale,
            "hints",
            &[OBJECT_NAME],
            None,
            attribute,
        )
        .map(str::to_owned);
        input.checked = checked;
        simple_form::render(&input)
    };

    let body = format!(
        "{}\n<div class=\"fields-group\">\n{}\n</div>\n\
         <div class=\"fields-group\">\n{}\n{}\n{}\n</div>\n\
         <div class=\"actions\">\n{}\n</div>\n",
        view.error_messages,
        simple_form::render(&display_name),
        boolean("usable", view.usable),
        boolean("trendable", view.trendable),
        boolean("listable", view.listable),
        simple_form::button("button", t(view.locale, "generic.save_changes"), "submit")
    );

    let form = simple_form::form_for(
        &Form {
            record: Record::Model {
                dom_class: DOM_CLASS,
                persisted_id: Some(view.tag_id),
            },
            as_name: None,
            url: view.url,
            html: Vec::new(),
            authenticity_token: view.authenticity_token,
        },
        &body,
    );

    let audit_log = audit_log(view);
    if view.dashboard {
        format!("{}{form}{audit_log}", dashboard(view))
    } else {
        format!("{form}{audit_log}")
    }
}

/// The `- if @tag.persisted?` block: a tag shown here always is.
fn audit_log(view: &Show<'_>) -> String {
    let heading = format!(
        "<hr class=\"spacer\">\n<h3>{}</h3>\n",
        escape_once_html(t(view.locale, "admin.instances.audit_log.title"))
    );
    if view.action_logs.is_empty() {
        return format!(
            "{heading}<p>{}</p>\n",
            escape_once_html(t(view.locale, "accounts.nothing_here"))
        );
    }
    let view_all = action_view::link_to(
        Some(&Content::text(t(
            view.locale,
            "admin.instances.audit_log.view_all",
        ))),
        view.action_logs_path,
        &[("class".to_owned(), AttrValue::str("button"))],
    );
    format!(
        "{heading}<div class=\"report-notes\">\n{}\n</div>\n{view_all}\n",
        view.action_logs.concat()
    )
}
