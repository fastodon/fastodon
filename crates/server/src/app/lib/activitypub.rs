use std::collections::HashMap;
use std::sync::OnceLock;

use fancy_regex::Regex as FancyRegex;
use regex::Regex;
use serde_json::{json, Map, Value};

pub mod activity;
pub mod dereferencer;
pub mod forwarder;
pub mod linked_data_signature;
pub mod object_integrity_proof;
pub mod opentelemetry;
pub mod parser;
pub mod tag_manager;

static ACRONYM_MAP: std::sync::LazyLock<HashMap<String, String>> = std::sync::LazyLock::new(|| {
    super::activitypub_data::ACRONYMS
        .iter()
        .map(|&(key, value)| (key.to_owned(), value.to_owned()))
        .collect()
});

fn acronym_alternation() -> &'static str {
    static PATTERN: OnceLock<String> = OnceLock::new();

    PATTERN.get_or_init(|| {
        let mut values: Vec<&str> = ACRONYM_MAP.values().map(String::as_str).collect();
        values.sort_by(|a, b| b.len().cmp(&a.len()).then(a.cmp(b)));

        values
            .iter()
            .map(|value| fancy_regex::escape(value).into_owned())
            .collect::<Vec<_>>()
            .join("|")
    })
}

static ACRONYMS_UNDERSCORE_REGEX: std::sync::LazyLock<FancyRegex> =
    std::sync::LazyLock::new(|| {
        FancyRegex::new(&format!(
            r"(?:(?<=([A-Za-z\d]))|\b)({})(?=\b|[^a-z])",
            acronym_alternation()
        ))
        .expect("the underscore acronym regex is valid")
    });

static ACRONYMS_CAMELIZE_REGEX: std::sync::LazyLock<FancyRegex> = std::sync::LazyLock::new(|| {
    FancyRegex::new(&format!(
        r"^(?:(?:{})(?=\b|[A-Z_])|[0-9A-Za-z_])",
        acronym_alternation()
    ))
    .expect("the camelize acronym regex is valid")
});

pub fn underscore(value: &str) -> String {
    static GUARD: OnceLock<Regex> = OnceLock::new();
    static ACRONYM_BOUNDARY: OnceLock<Regex> = OnceLock::new();
    static LOWER_UPPER: OnceLock<Regex> = OnceLock::new();

    let guard = GUARD.get_or_init(|| Regex::new(r"[A-Z-]|::").expect("valid"));

    if !guard.is_match(value) {
        return value.to_owned();
    }

    let mut word = value.replace("::", "/");

    word = ACRONYMS_UNDERSCORE_REGEX
        .replace_all(&word, |caps: &fancy_regex::Captures<'_, str>| {
            let separator = if caps.get(1).is_some() { "_" } else { "" };
            format!("{separator}{}", caps[2].to_lowercase())
        })
        .into_owned();

    let acronym_boundary =
        ACRONYM_BOUNDARY.get_or_init(|| Regex::new(r"([A-Z\d]+)([A-Z][a-z])").expect("valid"));
    word = acronym_boundary
        .replace_all(&word, "${1}_${2}")
        .into_owned();

    let lower_upper = LOWER_UPPER.get_or_init(|| Regex::new(r"([a-z\d])([A-Z])").expect("valid"));
    word = lower_upper.replace_all(&word, "${1}_${2}").into_owned();

    word.replace('-', "_").to_lowercase()
}

pub fn camelize_lower(value: &str) -> String {
    static SEGMENT: OnceLock<FancyRegex> = OnceLock::new();

    let mut string = ACRONYMS_CAMELIZE_REGEX
        .replace(value, |caps: &fancy_regex::Captures<'_, str>| {
            caps[0].to_lowercase()
        })
        .into_owned();

    let segment = SEGMENT.get_or_init(|| {
        FancyRegex::new(r"(?i)(?:_|(/))([a-z\d]*)").expect("the segment regex is valid")
    });

    string = segment
        .replace_all(&string, |caps: &fancy_regex::Captures<'_, str>| {
            let separator = caps.get(1).map_or("", |m| m.as_str());
            let word = &caps[2];

            let replacement = match ACRONYM_MAP.get(&word.to_lowercase()) {
                Some(acronym) if word == word.to_lowercase() => acronym.clone(),
                _ => capitalize(word),
            };

            format!("{separator}{replacement}")
        })
        .into_owned();

    string.replace('/', "::")
}

fn capitalize(value: &str) -> String {
    let mut chars = value.chars();

    match chars.next() {
        None => String::new(),
        Some(first) => first.to_uppercase().collect::<String>() + &chars.as_str().to_lowercase(),
    }
}

pub const ISO_639_1_REGIONAL: [&str; 4] = ["zh-CN", "zh-HK", "zh-TW", "zh-YUE"];

pub fn camel_lower_str(value: &str) -> String {
    if value.starts_with("_misskey") || ISO_639_1_REGIONAL.contains(&value) {
        return value.to_owned();
    }

    // The serializers' keys are a small set: each is converted once per thread.
    thread_local! {
        static CONVERTED: std::cell::RefCell<std::collections::HashMap<String, String>> =
            std::cell::RefCell::default();
    }
    CONVERTED.with(|converted| {
        let mut converted = converted.borrow_mut();
        if let Some(hit) = converted.get(value) {
            return hit.clone();
        }
        if converted.len() >= 4096 {
            converted.clear();
        }
        let camel = camelize_lower(&underscore(value));
        converted.insert(value.to_owned(), camel.clone());
        camel
    })
}

pub fn camel_lower(value: &Value) -> Value {
    camel_lower_with(value.clone(), camel_lower_str)
}

/// `camel_lower`, the value transformed in place.
pub fn camel_lower_with(value: Value, key: fn(&str) -> String) -> Value {
    match value {
        Value::Array(items) => Value::Array(
            items
                .into_iter()
                .map(|item| camel_lower_with(item, key))
                .collect(),
        ),
        Value::Object(_) => deep_transform_keys(value, key),
        Value::String(text) => Value::String(key(&text)),
        other => other,
    }
}

pub fn deep_transform_keys(value: Value, key: fn(&str) -> String) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.into_iter()
                .map(|(name, item)| (key(&name), deep_transform_keys(item, key)))
                .collect(),
        ),
        Value::Array(items) => Value::Array(
            items
                .into_iter()
                .map(|item| deep_transform_keys(item, key))
                .collect(),
        ),
        other => other,
    }
}

pub const NAMED_CONTEXTS: [(&str, &str); 4] = [
    ("activitystreams", "https://www.w3.org/ns/activitystreams"),
    ("security", "https://w3id.org/security/v1"),
    ("controlled_identifiers", "https://www.w3.org/ns/cid/v1"),
    ("webfinger", "https://purl.archive.org/socialweb/webfinger"),
];

fn extensions() -> &'static Vec<(String, Value)> {
    static TABLE: OnceLock<Vec<(String, Value)>> = OnceLock::new();

    TABLE.get_or_init(|| {
        super::activitypub_data::EXTENSION_NAMES
            .iter()
            .map(|&name| {
                (
                    name.to_owned(),
                    super::activitypub_data::extension_value(name)
                        .expect("generated extension name has a value"),
                )
            })
            .collect()
    })
}

pub fn extension(name: &str) -> Option<&'static Value> {
    extensions()
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value)
}

pub fn serialized_context(named: &[&str], extension_names: &[&str]) -> Value {
    let mut array: Vec<Value> = named
        .iter()
        .filter_map(|key| {
            NAMED_CONTEXTS
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, url)| Value::String((*url).to_owned()))
        })
        .collect();

    let mut merged = Map::new();
    for name in extension_names {
        if let Some(Value::Object(map)) = extension(name) {
            for (key, value) in map {
                merged.insert(key.clone(), value.clone());
            }
        }
    }

    if !merged.is_empty() {
        array.push(Value::Object(merged));
    }

    if array.len() == 1 {
        array.into_iter().next().expect("length checked")
    } else {
        json!(array)
    }
}

pub fn full_context() -> Value {
    let named: Vec<&str> = NAMED_CONTEXTS.iter().map(|(name, _)| *name).collect();
    let extension_names: Vec<&str> = extensions().iter().map(|(name, _)| name.as_str()).collect();

    serialized_context(&named, &extension_names)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinary_keys_camelize() {
        assert_eq!(camel_lower_str("in_reply_to"), "inReplyTo");
        assert_eq!(
            camel_lower_str("manually_approves_followers"),
            "manuallyApprovesFollowers"
        );
        assert_eq!(camel_lower_str("id"), "id");
    }

    #[test]
    fn acronyms_are_preserved_except_in_first_position() {
        assert_eq!(camel_lower_str("http_url"), "httpURL");
        assert_eq!(camel_lower_str("url_http"), "urlHttp");
        assert_eq!(camel_lower_str("thing_oauth"), "thingOAuth");
        assert_eq!(camel_lower_str("oauth_thing"), "oauthThing");
    }

    #[test]
    fn the_two_pass_throughs_are_exact() {
        assert_eq!(camel_lower_str("_misskey_quote"), "_misskey_quote");
        assert_eq!(camel_lower_str("zh-CN"), "zh-CN");

        assert_eq!(camel_lower_str("misskey_quote"), "misskeyQuote");
        assert_eq!(camel_lower_str("zh-cn"), "zhCn");
        assert_eq!(camel_lower_str("en-GB"), "enGb");
    }

    #[test]
    fn values_are_never_transformed() {
        let input = json!({ "in_reply_to": "a_value" });
        assert_eq!(camel_lower(&input), json!({ "inReplyTo": "a_value" }));

        assert_eq!(
            camel_lower(&json!({ "a_b": ["c_d"] })),
            json!({ "aB": ["c_d"] })
        );
    }

    #[test]
    fn strings_in_a_top_level_array_are_transformed() {
        assert_eq!(camel_lower(&json!(["c_d"])), json!(["cD"]));
        assert_eq!(camel_lower(&json!("bare_string")), json!("bareString"));
    }

    #[test]
    fn structures_recurse() {
        let input = json!({ "a_b": [{ "c_d": 1 }, { "e_f": 2 }] });
        assert_eq!(
            camel_lower(&input),
            json!({ "aB": [{ "cD": 1 }, { "eF": 2 }] })
        );
    }

    #[test]
    fn a_single_context_is_unwrapped() {
        assert_eq!(
            serialized_context(&["activitystreams"], &[]),
            json!("https://www.w3.org/ns/activitystreams")
        );
    }

    #[test]
    fn extensions_append_one_merged_object() {
        let context = serialized_context(&["activitystreams"], &["sensitive"]);

        assert_eq!(
            context,
            json!([
                "https://www.w3.org/ns/activitystreams",
                { "sensitive": "as:sensitive" }
            ])
        );
    }

    #[test]
    fn overlapping_extensions_merge() {
        let a = serialized_context(&["activitystreams"], &["emoji", "featured"]);
        let b = serialized_context(&["activitystreams"], &["featured", "emoji"]);

        assert_eq!(a, b, "the current overlaps agree, so order does not matter");
    }

    #[test]
    fn an_empty_selection_is_an_empty_array() {
        assert_eq!(serialized_context(&[], &[]), json!([]));
    }
}
