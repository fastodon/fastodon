use chrono::NaiveDateTime;
use serde_json::Value;

pub fn uri(json: &Value) -> Option<&Value> {
    non_null(json.get("id"))
}

pub fn shortcode(json: &Value) -> Option<String> {
    match json.get("name") {
        Some(Value::String(name)) => Some(name.replace(':', "")),
        _ => None,
    }
}

pub fn image_remote_url(json: &Value) -> Option<&Value> {
    non_null(json.get("icon").and_then(|icon| icon.get("url")))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdatedAt {
    FromString(String),

    None,
}

pub fn updated_source(json: &Value) -> UpdatedAt {
    match json.get("updated") {
        Some(Value::String(s)) => UpdatedAt::FromString(s.clone()),
        _ => UpdatedAt::None,
    }
}

pub fn updated_at(json: &Value) -> Option<NaiveDateTime> {
    match updated_source(json) {
        UpdatedAt::FromString(value) => {
            crate::vendor::ruby_datetime::parse_activitypub_datetime(&value)
        }
        UpdatedAt::None => None,
    }
}

fn non_null(value: Option<&Value>) -> Option<&Value> {
    match value {
        Some(Value::Null) | None => None,
        some => some,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn uri_passes_through_id() {
        assert_eq!(
            uri(&json!({ "id": "https://x/e" })),
            Some(&json!("https://x/e"))
        );
        assert_eq!(uri(&json!({ "id": null })), None);
        assert_eq!(uri(&json!({})), None);
    }

    #[test]
    fn shortcode_strips_all_colons() {
        assert_eq!(
            shortcode(&json!({ "name": ":sm:ile:" })),
            Some("smile".to_string())
        );
        assert_eq!(
            shortcode(&json!({ "name": "plain" })),
            Some("plain".to_string())
        );
        assert_eq!(shortcode(&json!({ "name": null })), None);
        assert_eq!(shortcode(&json!({})), None);

        assert_eq!(shortcode(&json!({ "name": 5 })), None);
        assert_eq!(shortcode(&json!({ "name": true })), None);
        assert_eq!(shortcode(&json!({ "name": [":"] })), None);
    }

    #[test]
    fn image_remote_url_digs_icon() {
        assert_eq!(
            image_remote_url(&json!({ "icon": { "url": "https://x/i.png" } })),
            Some(&json!("https://x/i.png"))
        );
        assert_eq!(image_remote_url(&json!({ "icon": { "url": null } })), None);
        assert_eq!(image_remote_url(&json!({ "icon": {} })), None);
        assert_eq!(image_remote_url(&json!({ "icon": null })), None);
        assert_eq!(image_remote_url(&json!({})), None);

        assert_eq!(image_remote_url(&json!({ "icon": "str" })), None);
        assert_eq!(image_remote_url(&json!({ "icon": ["a"] })), None);
    }

    #[test]
    fn updated_source_only_strings() {
        assert_eq!(
            updated_source(&json!({ "updated": "2026-03-04T05:06:07Z" })),
            UpdatedAt::FromString("2026-03-04T05:06:07Z".to_string())
        );
        assert_eq!(updated_source(&json!({ "updated": null })), UpdatedAt::None);
        assert_eq!(updated_source(&json!({})), UpdatedAt::None);

        assert_eq!(updated_source(&json!({ "updated": 5 })), UpdatedAt::None);
    }

    #[test]
    fn updated_at_parses_and_fails_closed() {
        assert_eq!(
            updated_at(&json!({ "updated": "2026-03-04T05:06:07+02:00" }))
                .unwrap()
                .to_string(),
            "2026-03-04 03:06:07"
        );
        assert_eq!(updated_at(&json!({ "updated": "garbage" })), None);
    }
}
