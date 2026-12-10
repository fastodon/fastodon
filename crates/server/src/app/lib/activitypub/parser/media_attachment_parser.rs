use crate::vendor::ruby_json::truthy;
use crate::vendor::ruby_string::is_blank;
use serde_json::{Map, Value};

use crate::app::helpers::json_ld_helper::{unsupported_uri_scheme, url_to_href, url_to_media_type};
use crate::vendor::addressable_uri::Uri;
use crate::vendor::ruby_string;

pub const MAX_DESCRIPTION_HARD_LENGTH_LIMIT: usize = 10_000;

const BASE83: &[u8] =
    b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz#$%*+,-.:;=?@[]^_{|}~";

pub fn remote_url(json: &Value) -> Option<String> {
    let obj = json.as_object()?;
    let url_val = obj.get("url").cloned().unwrap_or(Value::Null);
    let href = url_to_href(&url_val, None);
    resolve_remote(as_str(&href))
}

pub fn link_url(json: &Value) -> Option<String> {
    resolve_remote(json.get("href").and_then(Value::as_str))
}

pub fn thumbnail_remote_url(json: &Value) -> Option<String> {
    let obj = json.as_object()?;
    let candidate = match obj.get("icon").unwrap_or(&Value::Null) {
        Value::Object(icon) => match icon.get("url") {
            Some(Value::String(s)) => Some(s.as_str()),
            None | Some(Value::Null) => None,
            Some(_) => return None,
        },
        Value::String(s) => Some(s.as_str()),
        Value::Null => None,
        _ => return None,
    };
    resolve_remote(candidate)
}

fn resolve_remote(candidate: Option<&str>) -> Option<String> {
    let normalized = {
        let s = candidate?;
        match Uri::parse_str(s).and_then(|u| u.normalize()) {
            Ok(u) => u.to_s(),
            Err(_) => return None,
        }
    };
    (!unsupported_uri_scheme(Some(&normalized))).then_some(normalized)
}

pub fn description(json: &Value) -> Option<String> {
    let candidate = crate::app::helpers::json_ld_helper::first_lang_string(json, "summary")
        .filter(|value| !value.trim().is_empty())
        .or_else(|| {
            crate::app::helpers::json_ld_helper::first_lang_string(json, "name")
                .filter(|value| !value.trim().is_empty())
        })?;
    Some(
        ruby_string::strip(candidate)
            .chars()
            .take(MAX_DESCRIPTION_HARD_LENGTH_LIMIT)
            .collect(),
    )
}

pub fn focus(json: &Value) -> Option<&Value> {
    match json.as_object()?.get("focalPoint") {
        Some(Value::Null) | None => None,
        some => some,
    }
}

pub fn blurhash(json: &Value) -> Option<&Value> {
    let obj = json.as_object()?;
    if supported_blurhash(obj) {
        obj.get("blurhash")
    } else {
        None
    }
}

pub fn file_content_type(json: &Value) -> Option<Value> {
    let obj = json.as_object()?;
    match obj.get("mediaType") {
        Some(v) if truthy(v) => Some(v.clone()),
        _ => {
            let url_val = obj.get("url").cloned().unwrap_or(Value::Null);
            match url_to_media_type(&url_val, None) {
                Value::Null => None,
                v => Some(v),
            }
        }
    }
}

pub fn significantly_changes(
    json: &Value,
    prev_remote_url: Option<&str>,
    prev_thumbnail_remote_url: Option<&str>,
    prev_description: Option<&str>,
) -> bool {
    remote_url(json).as_deref() != prev_remote_url
        || thumbnail_remote_url(json).as_deref() != prev_thumbnail_remote_url
        || description(json).as_deref() != prev_description
}

fn supported_blurhash(obj: &Map<String, Value>) -> bool {
    let Some(Value::String(bh)) = obj.get("blurhash") else {
        return false;
    };

    if is_blank(bh) {
        return false;
    }

    if !bh
        .split('\n')
        .any(|line| !line.is_empty() && line.bytes().all(is_base83))
    {
        return false;
    }

    let first = bh.as_bytes()[0];
    if !is_base83(first) {
        return false;
    }
    let size_flag = BASE83.iter().position(|&c| c == first).unwrap();
    let y_comp = size_flag / 9 + 1;
    let x_comp = size_flag % 9 + 1;

    if bh.chars().count() != 4 + 2 * x_comp * y_comp {
        return false;
    }

    x_comp <= 5 && y_comp <= 5
}

fn is_base83(byte: u8) -> bool {
    BASE83.contains(&byte)
}

fn as_str(value: &Value) -> Option<&str> {
    value.as_str()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn remote_url_normalizes_and_gates_scheme() {
        assert_eq!(
            remote_url(&json!({ "url": "https://x/a.png" })),
            Some("https://x/a.png".to_string())
        );

        assert_eq!(remote_url(&json!({ "url": "a.png" })), None);
        assert_eq!(remote_url(&json!({})), None);

        assert_eq!(remote_url(&json!(5)), None);
        assert_eq!(remote_url(&json!(["x"])), None);
    }

    #[test]
    fn thumbnail_hash_or_string_icon() {
        assert_eq!(
            thumbnail_remote_url(&json!({ "icon": { "url": "https://x/t.png" } })),
            Some("https://x/t.png".to_string())
        );
        assert_eq!(
            thumbnail_remote_url(&json!({ "icon": "https://x/t2.png" })),
            Some("https://x/t2.png".to_string())
        );
        assert_eq!(
            thumbnail_remote_url(&json!({ "icon": { "url": null } })),
            None
        );

        assert_eq!(thumbnail_remote_url(&json!({ "icon": { "url": 5 } })), None);
        assert_eq!(thumbnail_remote_url(&json!({ "icon": 5 })), None);
    }

    #[test]
    fn description_prefers_summary() {
        assert_eq!(
            description(&json!({ "summary": "  hi  ", "name": "n" })),
            Some("hi".to_string())
        );
        assert_eq!(description(&json!({ "name": "n" })), Some("n".to_string()));
        assert_eq!(
            description(&json!({ "summary": "   " , "name": "n" })),
            Some("n".to_string())
        );
        assert_eq!(description(&json!({})), None);

        assert_eq!(description(&json!({ "summary": 5 })), None);
        assert_eq!(
            description(&json!({ "summaryMap": { "de": "Hallo" } })),
            Some("Hallo".to_owned())
        );
        assert_eq!(
            description(&json!({ "summary": { "@value": "Hi" } })),
            Some("Hi".to_owned())
        );
    }

    #[test]
    fn blurhash_supported_gate() {
        let bh = "LEHV6nWY2fEeSc2fGoIH2fGoOSKb";
        assert_eq!(bh.chars().count(), 28);
        assert_eq!(blurhash(&json!({ "blurhash": bh })), Some(&json!(bh)));

        assert_eq!(blurhash(&json!({ "blurhash": "LEHV6nWY" })), None);

        assert_eq!(blurhash(&json!({ "blurhash": "" })), None);

        assert_eq!(blurhash(&json!({ "blurhash": 5 })), None);
        assert_eq!(blurhash(&json!({ "blurhash": format!("\n{bh}") })), None);
    }

    #[test]
    fn file_content_type_prefers_media_type() {
        assert_eq!(
            file_content_type(&json!({ "mediaType": "image/png" })),
            Some(json!("image/png"))
        );
        assert_eq!(
            file_content_type(&json!({ "mediaType": false, "url": "x" })),
            None
        );
        assert_eq!(file_content_type(&json!({})), None);
    }

    #[test]
    fn focus_passthrough() {
        assert_eq!(
            focus(&json!({ "focalPoint": [0.1, 0.2] })),
            Some(&json!([0.1, 0.2]))
        );
        assert_eq!(focus(&json!({ "focalPoint": null })), None);
        assert_eq!(focus(&json!({})), None);
    }
}
