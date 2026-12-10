use indexmap::IndexMap;

use crate::app::helpers::application_helper;
use crate::config::propshaft::Assets;
use crate::vendor::action_view::{self, AttrValue, Content};

pub const FILTERS: [&str; 46] = [
    "origin",
    "status",
    "role_ids",
    "username",
    "by_domain",
    "display_name",
    "email",
    "ip",
    "invited_by",
    "order",
    "local",
    "remote",
    "by_domain",
    "shortcode",
    "resolved",
    "unresolved",
    "account_id",
    "target_account_id",
    "by_target_domain",
    "target_origin",
    "trending",
    "status",
    "status",
    "trending",
    "locale",
    "trending",
    "locale",
    "limited",
    "by_domain",
    "availability",
    "available",
    "expired",
    "relationship",
    "status",
    "by_domain",
    "activity",
    "order",
    "location",
    "published",
    "unpublished",
    "action_type",
    "account_id",
    "target_account_id",
    "target_domain",
    "media",
    "report_id",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParamValue {
    One(String),
    Many(Vec<String>),
}

pub type Params = IndexMap<String, Option<ParamValue>>;

fn permitted(params: &Params) -> Params {
    params
        .iter()
        .filter(|(key, _)| FILTERS.contains(&key.as_str()))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

fn escape_query(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(byte as char);
        } else if byte == b' ' {
            out.push('+');
        } else {
            crate::vendor::hex::push_percent_upper(&mut out, byte);
        }
    }
    out
}

pub fn filtered_url_for(path: &str, current: &Params, more: &Params) -> String {
    let mut params = permitted(current);
    for (key, value) in more {
        params.insert(key.clone(), value.clone());
    }
    let query = params
        .iter()
        .flat_map(|(key, value)| match value {
            Some(ParamValue::One(value)) => {
                vec![format!("{}={}", escape_query(key), escape_query(value))]
            }
            Some(ParamValue::Many(values)) => values
                .iter()
                .map(|value| format!("{}%5B%5D={}", escape_query(key), escape_query(value)))
                .collect(),
            None => Vec::new(),
        })
        .collect::<Vec<_>>()
        .join("&");
    if query.is_empty() {
        path.to_owned()
    } else {
        format!("{path}?{query}")
    }
}

pub fn selected(path: &str, current: &Params, more: &Params) -> bool {
    filtered_url_for(path, current, &permitted(current)) == filtered_url_for(path, current, more)
}

pub fn filter_link_to(
    text: &str,
    path: &str,
    current: &Params,
    link_to_params: &Params,
    link_class_params: Option<&Params>,
) -> String {
    let class_params = link_class_params.unwrap_or(link_to_params);
    let selected = selected(path, current, class_params);
    action_view::link_to(
        Some(&Content::text(text)),
        &filtered_url_for(path, current, link_to_params),
        &[
            (
                "class".to_owned(),
                AttrValue::str(if selected { "selected" } else { "" }),
            ),
            (
                "aria-current".to_owned(),
                if selected {
                    AttrValue::str("true")
                } else {
                    AttrValue::Nil
                },
            ),
        ],
    )
}

pub fn table_link_to(
    assets: &Assets,
    icon: &str,
    text: &str,
    path: &str,
    options: &[(&str, &str)],
) -> String {
    table_link_to_icon(
        &application_helper::material_symbol(assets, icon),
        text,
        path,
        options,
    )
}

/// `table_link_to` with the `material_symbol` already rendered.
pub fn table_link_to_icon(
    icon_html: &str,
    text: &str,
    path: &str,
    options: &[(&str, &str)],
) -> String {
    let body = action_view::safe_join(&[Content::safe(icon_html), Content::text(text)], "");
    let mut attributes = options
        .iter()
        .filter(|(key, _)| *key != "class")
        .map(|(key, value)| ((*key).to_owned(), AttrValue::str(*value)))
        .collect::<Vec<_>>();
    attributes.push(("class".to_owned(), AttrValue::str("table-action-link")));
    action_view::link_to(Some(&Content::safe(body)), path, &attributes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(values: &[(&str, Option<&str>)]) -> Params {
        values
            .iter()
            .map(|(key, value)| {
                (
                    (*key).to_owned(),
                    value.map(|value| ParamValue::One(value.to_owned())),
                )
            })
            .collect()
    }

    #[test]
    fn filter_links_preserve_only_filters_and_follow_rails_selection() {
        let current = params(&[
            ("controller", Some("admin/accounts")),
            ("status", Some("active")),
            ("page", Some("3")),
        ]);
        let same = params(&[("status", Some("active"))]);
        let changed = params(&[("status", Some("pending review"))]);
        assert_eq!(
            filter_link_to("Active", "/admin/accounts", &current, &same, None),
            "<a class=\"selected\" aria-current=\"true\" href=\"/admin/accounts?status=active\">Active</a>"
        );
        assert_eq!(
            filter_link_to("Pending", "/admin/accounts", &current, &changed, None),
            "<a class=\"\" href=\"/admin/accounts?status=pending+review\">Pending</a>"
        );
        let cleared = params(&[("status", None)]);
        assert_eq!(
            filtered_url_for("/admin/accounts", &current, &cleared),
            "/admin/accounts"
        );
        let roles = IndexMap::from([(
            "role_ids".to_owned(),
            Some(ParamValue::Many(vec!["2".to_owned(), "5".to_owned()])),
        )]);
        assert_eq!(
            filtered_url_for("/admin/accounts", &Params::new(), &roles),
            "/admin/accounts?role_ids%5B%5D=2&role_ids%5B%5D=5"
        );

        let assets = Assets::from_svgs([(
            "400-24px/edit.svg".to_owned(),
            "<svg viewBox=\"0 0 1 1\"></svg>".to_owned(),
        )]);
        let table = table_link_to(&assets, "edit", "Edit", "/edit", &[("class", "old")]);
        assert!(table.contains("class=\"table-action-link\""));
        assert!(table.contains("<svg"));
        assert!(table.ends_with(" Edit</a>"));
    }
}
