use crate::vendor::ruby_json::truthy;
use chrono::NaiveDateTime;
use serde_json::Value;

use crate::app::helpers::json_ld_helper::{blank, equals_or_includes};

pub const MAX_ITEMS: usize = 500;

fn items(json: &Value) -> Option<Vec<&Value>> {
    let source = match json.get("anyOf") {
        Some(v) if truthy(v) => v,
        _ => json.get("oneOf").unwrap_or(&Value::Null),
    };
    match source {
        Value::Array(items) => Some(items.iter().take(MAX_ITEMS).collect()),
        _ => None,
    }
}

pub fn valid(json: &Value) -> bool {
    let type_val = json.get("type").unwrap_or(&Value::Null);
    equals_or_includes(type_val, &Value::String("Question".to_string())) && items(json).is_some()
}

pub fn multiple(json: &Value) -> bool {
    matches!(json.get("anyOf"), Some(Value::Array(_)))
}

pub fn voters_count(json: &Value) -> Option<&Value> {
    json.get("votersCount")
}

pub fn options(json: &Value) -> Vec<Value> {
    let Some(items) = items(json) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in items {
        let Value::Object(_) = item else {
            continue;
        };
        let name = item.get("name").unwrap_or(&Value::Null);
        if !blank(name) {
            out.push(name.clone());
            continue;
        }
        match item.get("content") {
            Some(content) if truthy(content) => out.push(content.clone()),
            _ => {}
        }
    }
    out
}

pub fn cached_tallies(json: &Value) -> Vec<Value> {
    let Some(items) = items(json) else {
        return Vec::new();
    };
    let zero = Value::from(0);
    items
        .iter()
        .map(|item| {
            let dug = item
                .get("replies")
                .and_then(|replies| replies.get("totalItems"));
            match dug {
                Some(v) if truthy(v) => v.clone(),
                _ => zero.clone(),
            }
        })
        .collect()
}

pub fn significantly_changes(json: &Value, prev_options: &[Value], prev_multiple: bool) -> bool {
    options(json) != prev_options || multiple(json) != prev_multiple
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExpiresAt {
    Now,

    FromString(String),

    None,
}

pub fn expires_source(json: &Value) -> ExpiresAt {
    match json.get("closed") {
        Some(Value::String(s)) => ExpiresAt::FromString(s.clone()),
        Some(v) if truthy(v) => ExpiresAt::Now,
        _ => match json.get("endTime") {
            Some(Value::String(s)) => ExpiresAt::FromString(s.clone()),
            _ => ExpiresAt::None,
        },
    }
}

pub fn expires_at(json: &Value, now: NaiveDateTime) -> Option<NaiveDateTime> {
    match expires_source(json) {
        ExpiresAt::Now => Some(now),
        ExpiresAt::FromString(value) => {
            crate::vendor::ruby_datetime::parse_activitypub_datetime(&value)
        }
        ExpiresAt::None => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn valid_needs_question_and_an_array() {
        assert!(valid(
            &json!({ "type": "Question", "oneOf": [{ "name": "A" }] })
        ));
        assert!(valid(&json!({ "type": ["Question"], "anyOf": [] })));
        assert!(!valid(
            &json!({ "type": "Note", "oneOf": [{ "name": "A" }] })
        ));
        assert!(!valid(&json!({ "type": "Question" })));

        assert!(!valid(&json!({ "type": "Question", "anyOf": "x" })));
        assert!(!valid(&json!({ "type": "Question", "anyOf": 5 })));
        assert!(!valid(&json!({ "type": "Question", "anyOf": { "a": 1 } })));
    }

    #[test]
    fn multiple_is_anyof_array() {
        assert!(multiple(&json!({ "anyOf": [] })));
        assert!(!multiple(&json!({ "oneOf": [] })));
        assert!(!multiple(&json!({ "anyOf": "x" })));
    }

    #[test]
    fn options_prefers_name_then_content() {
        assert_eq!(
            options(&json!({ "oneOf": [
                { "name": "", "content": "C" },
                { "content": "only" },
                { "name": "N" },
                {},
            ] })),
            vec![json!("C"), json!("only"), json!("N")]
        );

        assert_eq!(
            options(&json!({ "oneOf": ["str", 5, { "name": "keep" }] })),
            vec![json!("keep")]
        );
    }

    #[test]
    fn cached_tallies_is_one_per_item() {
        assert_eq!(
            cached_tallies(&json!({ "oneOf": [
                { "replies": { "totalItems": 7 } },
                { "name": "x" },
                "hostile",
            ] })),
            vec![json!(7), json!(0), json!(0)]
        );
    }

    #[test]
    fn expires_source_branches() {
        assert_eq!(
            expires_source(&json!({ "closed": "2026-01-02T00:00:00Z" })),
            ExpiresAt::FromString("2026-01-02T00:00:00Z".to_string())
        );
        assert_eq!(expires_source(&json!({ "closed": true })), ExpiresAt::Now);
        assert_eq!(
            expires_source(&json!({ "closed": { "x": 1 } })),
            ExpiresAt::Now
        );
        assert_eq!(
            expires_source(&json!({ "closed": false, "endTime": "2026-03-04" })),
            ExpiresAt::FromString("2026-03-04".to_string())
        );
        assert_eq!(expires_source(&json!({ "closed": false })), ExpiresAt::None);

        assert_eq!(expires_source(&json!({ "endTime": 5 })), ExpiresAt::None);
    }

    #[test]
    fn expires_at_parses_and_fails_closed() {
        let now = chrono::NaiveDate::from_ymd_opt(2026, 1, 1)
            .unwrap()
            .and_hms_opt(2, 3, 4)
            .unwrap();
        assert_eq!(expires_at(&json!({ "closed": true }), now), Some(now));
        assert_eq!(
            expires_at(&json!({ "endTime": "2026-03-04" }), now)
                .unwrap()
                .to_string(),
            "2026-03-04 00:00:00"
        );
        assert_eq!(expires_at(&json!({ "endTime": "garbage" }), now), None);
    }
}
