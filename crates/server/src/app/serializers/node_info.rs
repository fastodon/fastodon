use serde_json::{json, Map, Value};

pub const SCHEMA_REL: &str = "http://nodeinfo.diaspora.software/ns/schema/2.0";
pub const VERSION: &str = "2.0";
pub const SOFTWARE_NAME: &str = "mastodon";
pub const PROTOCOLS: [&str; 1] = ["activitypub"];

pub fn camel_lower_str(value: &str) -> String {
    crate::app::lib::activitypub::camelize_lower(&crate::app::lib::activitypub::underscore(value))
}

pub fn camel_lower(value: &Value) -> Value {
    match value {
        Value::Array(items) => Value::Array(items.iter().map(camel_lower).collect()),
        Value::Object(map) => {
            let mut out = Map::new();
            for (key, item) in map {
                out.insert(camel_lower_str(key), camel_lower(item));
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Usage {
    pub users_total: i64,
    pub active_month: i64,
    pub active_halfyear: i64,
    pub local_posts: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeInfo {
    pub software_version: String,
    pub usage: Usage,
    pub open_registrations: bool,
    pub node_name: String,
    pub node_description: String,
    pub opt_in_server_directory: bool,
    pub opt_in_server_recommendation: bool,
}

pub fn document(record: &NodeInfo) -> Value {
    camel_lower(&json!({
        "version": VERSION,
        "software": { "name": SOFTWARE_NAME, "version": record.software_version },
        "protocols": PROTOCOLS,
        "services": { "outbound": [], "inbound": [] },
        "usage": {
            "users": {
                "total": record.usage.users_total,
                "active_month": record.usage.active_month,
                "active_halfyear": record.usage.active_halfyear,
            },
            "local_posts": record.usage.local_posts,
        },
        "open_registrations": record.open_registrations,
        "metadata": {
            "nodeName": record.node_name,
            "nodeDescription": record.node_description,
            "optInServerDirectory": record.opt_in_server_directory,
            "optInServerRecommendation": record.opt_in_server_recommendation,
        },
    }))
}

pub fn discovery(nodeinfo_schema_url: &str) -> Value {
    camel_lower(&json!({
        "links": [{ "rel": SCHEMA_REL, "href": nodeinfo_schema_url }],
    }))
}

pub fn open_registrations(registrations_mode: &str, single_user_mode: bool) -> bool {
    registrations_mode != "none" && !single_user_mode
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_document_matches_the_rails_adapter() {
        let record = NodeInfo {
            software_version: "4.6.3".to_owned(),
            usage: Usage {
                users_total: 3,
                active_month: 0,
                active_halfyear: 0,
                local_posts: 11,
            },
            open_registrations: false,
            node_name: "Mastodon".to_owned(),
            node_description: String::new(),
            opt_in_server_directory: true,
            opt_in_server_recommendation: false,
        };
        assert_eq!(
            serde_json::to_string(&document(&record)).unwrap(),
            r#"{"version":"2.0","software":{"name":"mastodon","version":"4.6.3"},"protocols":["activitypub"],"services":{"outbound":[],"inbound":[]},"usage":{"users":{"total":3,"activeMonth":0,"activeHalfyear":0},"localPosts":11},"openRegistrations":false,"metadata":{"nodeName":"Mastodon","nodeDescription":"","optInServerDirectory":true,"optInServerRecommendation":false}}"#
        );
    }

    #[test]
    fn the_discovery_document_matches_the_rails_adapter() {
        assert_eq!(
            serde_json::to_string(&discovery("http://localhost:3000/nodeinfo/2.0")).unwrap(),
            r#"{"links":[{"rel":"http://nodeinfo.diaspora.software/ns/schema/2.0","href":"http://localhost:3000/nodeinfo/2.0"}]}"#
        );
    }

    #[test]
    fn registrations_are_open_unless_closed_or_single_user() {
        assert!(open_registrations("open", false));
        assert!(open_registrations("approved", false));
        assert!(!open_registrations("none", false));
        assert!(!open_registrations("open", true));
    }
}
