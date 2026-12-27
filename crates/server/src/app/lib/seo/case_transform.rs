use serde_json::Value;

use crate::app::lib::activitypub::{camel_lower_with, camelize_lower, underscore};

pub const PREFIX_KEYS: [&str; 3] = ["context", "id", "type"];

pub fn camel_lower_str(value: &str) -> String {
    if PREFIX_KEYS.contains(&value) {
        format!("@{value}")
    } else {
        camelize_lower(&underscore(value))
    }
}

pub fn camel_lower(value: &Value) -> Value {
    camel_lower_with(value.clone(), camel_lower_str)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn prefix_keys_become_keywords() {
        assert_eq!(camel_lower_str("context"), "@context");
        assert_eq!(camel_lower_str("id"), "@id");
        assert_eq!(camel_lower_str("type"), "@type");
    }

    #[test]
    fn ordinary_keys_camelize() {
        assert_eq!(camel_lower_str("in_reply_to"), "inReplyTo");
        assert_eq!(camel_lower_str("preferred_username"), "preferredUsername");
    }

    #[test]
    fn no_misskey_or_regional_passthrough() {
        assert_eq!(camel_lower_str("_misskey_quote"), "MisskeyQuote");
        assert_eq!(camel_lower_str("zh-CN"), "zhCn");
    }

    #[test]
    fn hash_transforms_keys_only() {
        assert_eq!(
            camel_lower(&json!({ "in_reply_to": "a_value", "id": 1 })),
            json!({ "inReplyTo": "a_value", "@id": 1 })
        );
        assert_eq!(
            camel_lower(&json!({ "a_b": ["c_d"] })),
            json!({ "aB": ["c_d"] })
        );
        assert_eq!(camel_lower(&json!(["c_d"])), json!(["cD"]));
    }
}
