use crate::vendor::ruby_string::is_blank;
use serde_json::Value;
use std::collections::HashSet;

use crate::vendor::json_ld::context::{DocumentLoader, Options};
use crate::vendor::json_ld::{compact as jsonld_compact, to_rdf, JsonLdError};

pub const UNSUPPORTED_JSONLD_KEYWORDS: [&str; 3] = ["@graph", "@included", "@reverse"];

pub const PUBLIC_URI: &str = "https://www.w3.org/ns/activitystreams#Public";
pub const PUBLIC_COMPACTED: &str = "as:Public";

pub fn equals_or_includes(haystack: &Value, needle: &Value) -> bool {
    match haystack {
        Value::Array(items) => items.contains(needle),
        other => other == needle,
    }
}

pub fn equals_or_includes_any(haystack: &Value, needles: &[Value]) -> bool {
    needles
        .iter()
        .any(|needle| equals_or_includes(haystack, needle))
}

pub fn blank(value: &Value) -> bool {
    match value {
        Value::Null | Value::Bool(false) => true,
        Value::Bool(true) | Value::Number(_) => false,
        Value::String(text) => crate::vendor::ruby_string::is_blank(text),
        Value::Array(items) => items.is_empty(),
        Value::Object(map) => map.is_empty(),
    }
}

pub fn present(value: &Value) -> bool {
    !blank(value)
}

pub fn first_of_value(value: &Value) -> Value {
    match value {
        Value::Array(items) => items.first().cloned().unwrap_or(Value::Null),
        other => other.clone(),
    }
}

pub fn first_lang_string<'a>(json: &'a Value, name: &str) -> Option<&'a str> {
    let object = json.as_object()?;
    if let Some(value) = object.get(name) {
        let value = value
            .as_array()
            .and_then(|values| values.first())
            .unwrap_or(value);
        return value
            .as_str()
            .or_else(|| value.get("@value").and_then(Value::as_str));
    }
    object
        .get(&format!("{name}Map"))
        .and_then(Value::as_object)
        .and_then(|values| values.values().next())
        .and_then(Value::as_str)
}

pub fn as_array(value: &Value) -> Vec<Value> {
    match value {
        Value::Null => Vec::new(),
        Value::Array(items) => items.clone(),
        other => vec![other.clone()],
    }
}

pub fn value_or_id(value: &Value) -> Option<Value> {
    match value {
        Value::String(_) | Value::Null => Some(value.clone()),
        Value::Object(map) => Some(map.get("id").cloned().unwrap_or(Value::Null)),

        _ => None,
    }
}

pub fn unsupported_uri_scheme(uri: Option<&str>) -> bool {
    uri.is_none_or(|uri| !uri.starts_with("http://") && !uri.starts_with("https://"))
}

pub fn non_matching_uri_hosts(base_url: &str, comparison_url: Option<&str>) -> Option<bool> {
    if unsupported_uri_scheme(comparison_url) {
        return Some(true);
    }

    let needle = host_of(comparison_url?)?;
    let haystack = host_of(base_url)?;

    Some(!haystack.eq_ignore_ascii_case(&needle))
}

fn host_of(url: &str) -> Option<String> {
    crate::vendor::addressable_uri::Uri::parse(url.as_bytes())
        .ok()
        .and_then(|uri| uri.host().map(str::to_owned))
}

pub fn url_to_href(value: &Value, preferred_type: Option<&str>) -> Value {
    let items = normalize_links(value);

    let single = select_link(&items, value, preferred_type);

    match single {
        None => Value::Null,
        Some(Value::String(text)) => Value::String(text),
        Some(Value::Object(map)) => map.get("href").cloned().unwrap_or(Value::Null),

        Some(_) => Value::Null,
    }
}

pub fn url_to_media_type(value: &Value, preferred_type: Option<&str>) -> Value {
    let items = normalize_links(value);

    let Some(items) = items else {
        return Value::Null;
    };

    if matches!(items.first(), Some(Value::String(_))) {
        return Value::Null;
    }

    match find_by_type(&items, preferred_type) {
        Some(Value::Object(map)) => map.get("mediaType").cloned().unwrap_or(Value::Null),
        _ => Value::Null,
    }
}

fn normalize_links(value: &Value) -> Option<Vec<Value>> {
    match value {
        Value::Object(_) => Some(vec![value.clone()]),
        Value::Array(items) => Some(items.clone()),
        _ => None,
    }
}

fn select_link(
    items: &Option<Vec<Value>>,
    original: &Value,
    preferred_type: Option<&str>,
) -> Option<Value> {
    match items {
        Some(items) => {
            if matches!(items.first(), Some(Value::String(_))) {
                items.first().cloned()
            } else {
                find_by_type(items, preferred_type)
            }
        }

        None => Some(original.clone()),
    }
}

fn find_by_type(items: &[Value], preferred_type: Option<&str>) -> Option<Value> {
    items
        .iter()
        .find(|link| match preferred_type {
            None => true,
            Some(preferred) => {
                let declared = link
                    .get("mimeType")
                    .and_then(Value::as_str)
                    .filter(|text| !is_blank(text))
                    .unwrap_or("text/html");

                declared == preferred
            }
        })
        .cloned()
}

pub fn unsupported_jsonld_features(json: &Value) -> bool {
    match json {
        Value::Object(map) => map.iter().any(|(key, value)| {
            UNSUPPORTED_JSONLD_KEYWORDS.contains(&key.as_str())
                || unsupported_jsonld_features(value)
        }),
        Value::Array(items) => items.iter().any(unsupported_jsonld_features),
        _ => false,
    }
}

/// Tests whether a compacted JSON-LD document can be read differently from another document
/// standing for the very same RDF dataset, by code that reads the JSON tree rather than the
/// dataset. `json` is a document compacted against our context.
pub fn ambiguous_jsonld_structure(json: &Value) -> bool {
    fn walk(json: &Value, described_ids: &mut HashSet<String>, known_term: bool) -> bool {
        match json {
            Value::Array(items) => items
                .iter()
                .any(|value| walk(value, described_ids, known_term)),
            Value::Object(map) => {
                if map.contains_key("@value") {
                    return known_term
                        && map.keys().any(|key| key != "@value" && key != "@language");
                }

                let id = match map.get("id") {
                    Some(Value::Null) | Some(Value::Bool(false)) | None => map.get("@id"),
                    present => present,
                };
                let has_members = map
                    .keys()
                    .any(|key| key != "id" && key != "@id" && key != "@context");
                if let Some(Value::String(id)) = id {
                    if has_members && !described_ids.insert(id.clone()) {
                        return true;
                    }
                }

                // Keys of a document compacted against our context are either our terms, or
                // contain a colon
                map.iter()
                    .filter(|(key, _)| !matches!(key.as_str(), "id" | "@id" | "@context"))
                    .any(|(key, value)| {
                        walk(
                            value,
                            described_ids,
                            !key.starts_with('@') && !key.contains(':'),
                        )
                    })
            }
            _ => false,
        }
    }

    walk(json, &mut HashSet::new(), false)
}

pub fn jsonld_within_limits(json: &Value) -> bool {
    fn remaining(json: &Value, budget: i64) -> Option<i64> {
        let mut budget = budget - 1;
        match json {
            Value::Object(map) => {
                for (key, value) in map {
                    if UNSUPPORTED_JSONLD_KEYWORDS.contains(&key.as_str()) || budget < 1 {
                        return None;
                    }
                    budget = remaining(value, budget)?;
                }
            }
            Value::Array(items) => {
                for value in items {
                    if budget < 1 {
                        return None;
                    }
                    budget = remaining(value, budget)?;
                }
            }
            _ => {}
        }
        (budget >= 0).then_some(budget)
    }
    remaining(json, 1_000).is_some()
}

pub fn supported_context(json: Option<&Value>, activitystreams_context: &str) -> bool {
    json.is_some_and(|json| {
        equals_or_includes(
            json.get("@context").unwrap_or(&Value::Null),
            &Value::String(activitystreams_context.to_owned()),
        )
    })
}

pub fn supported_security_context(json: Option<&Value>) -> bool {
    supported_context(json, "https://w3id.org/security/v1")
}

pub fn safe_prefetched_embed(account_uri: &str, object: &Value, context: &Value) -> Option<Value> {
    let map = object.as_object()?;
    let mut merged = map.clone();
    merged.insert("@context".to_owned(), context.clone());
    let merged = Value::Object(merged);

    let attributed = value_or_id(&first_of_value(
        merged.get("attributedTo").unwrap_or(&Value::Null),
    ));
    if attributed.as_ref().and_then(Value::as_str) != Some(account_uri) {
        return None;
    }
    let id = merged.get("id").and_then(Value::as_str);

    if non_matching_uri_hosts(account_uri, id).unwrap_or(true) {
        return None;
    }
    Some(merged)
}

pub fn response_successful(code: u16) -> bool {
    (200..300).contains(&code)
}

pub fn response_error_unsalvageable(code: u16) -> bool {
    code == 501 || ((400..500).contains(&code) && !matches!(code, 401 | 408 | 429))
}

pub fn valid_activitypub_content_type(mime_type: Option<&str>, header: Option<&str>) -> bool {
    match mime_type {
        Some("application/activity+json") => return true,
        Some("application/ld+json") => {}
        _ => return false,
    }
    header.is_some_and(|header| {
        header.split(';').map(str::trim).any(|part| {
            part.strip_prefix("profile=\"").is_some_and(|rest| {
                let mut inner = rest.chars();
                inner.next_back();
                inner
                    .as_str()
                    .split_whitespace()
                    .any(|profile| profile == "https://www.w3.org/ns/activitystreams")
            })
        })
    })
}

pub fn body_to_json(body: &str, compare_id: Option<&str>) -> Option<Value> {
    let json: Value = serde_json::from_str(body).ok()?;
    if let Some(expected) = compare_id.filter(|value| !value.is_empty()) {
        if json.get("id").and_then(Value::as_str) != Some(expected) {
            return None;
        }
    }
    Some(json)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RaiseOnError {
    All,

    Temporary,

    None,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FetchError {
    #[error("unexpected response: HTTP {0}")]
    UnexpectedResponse(u16),
    #[error("request failed: {0:?}")]
    Request(crate::app::lib::request::Error),
}

pub async fn fetch_resource_without_id_validation(
    uri: &str,
    raise_on_error: RaiseOnError,
    date: &str,
    environment: &crate::app::lib::request::Environment,
    signer: Option<crate::app::lib::request::Signer<'_>>,
    body_limit: usize,
) -> Result<Option<Value>, FetchError> {
    fetch_resource_without_id_validation_with(
        uri,
        true,
        raise_on_error,
        date,
        environment,
        signer,
        body_limit,
    )
    .await
}

/// `fetch_resource_without_id_validation(uri, allow_redirects:, ...)`. Without redirects, the
/// request does not follow them and only a response served from `uri` itself is accepted.
pub async fn fetch_resource_without_id_validation_with(
    uri: &str,
    allow_redirects: bool,
    raise_on_error: RaiseOnError,
    date: &str,
    environment: &crate::app::lib::request::Environment,
    signer: Option<crate::app::lib::request::Signer<'_>>,
    body_limit: usize,
) -> Result<Option<Value>, FetchError> {
    let mut request =
        crate::app::lib::request::PreparedRequest::new("get", uri, date, None, environment)
            .map_err(FetchError::Request)?;
    request.add_headers("Accept", "application/activity+json, application/ld+json");
    if !allow_redirects {
        request.no_follow();
    }
    let signer = signer.cloned();
    let uri = uri.to_owned();

    crate::app::lib::request::detached(move || {
        let mut response = request
            .perform(signer.as_ref())
            .map_err(FetchError::Request)?;

        let code = response.code;
        if !response_successful(code)
            && (raise_on_error == RaiseOnError::All
                || (!response_error_unsalvageable(code)
                    && raise_on_error == RaiseOnError::Temporary))
        {
            return Err(FetchError::UnexpectedResponse(code));
        }

        let mime_type = response.mime_type();
        let header = response.content_type_header().map(str::to_owned);
        if code != 200
            || !valid_activitypub_content_type(mime_type.as_deref(), header.as_deref())
            || !(allow_redirects || response.url == uri)
        {
            return Ok(None);
        }

        let body = response
            .body_with_limit(body_limit)
            .map_err(FetchError::Request)?;
        Ok(body_to_json(&String::from_utf8_lossy(&body), None))
    })
    .await
}

pub async fn fetch_resource(
    uri: &str,
    allow_redirects: bool,
    raise_on_error: RaiseOnError,
    date: &str,
    environment: &crate::app::lib::request::Environment,
    signer: Option<crate::app::lib::request::Signer<'_>>,
    body_limit: usize,
) -> Result<Option<Value>, FetchError> {
    let mut uri = uri.to_owned();
    if allow_redirects {
        let Some(json) = fetch_resource_without_id_validation(
            &uri,
            raise_on_error,
            date,
            environment,
            signer,
            body_limit,
        )
        .await?
        else {
            return Ok(None);
        };
        let id = json.get("id").and_then(Value::as_str);
        if !json.is_object() || unsupported_uri_scheme(id) {
            return Ok(None);
        }
        uri = id.unwrap_or_default().to_owned();
    }

    let json = fetch_resource_without_id_validation_with(
        &uri,
        false,
        raise_on_error,
        date,
        environment,
        signer,
        body_limit,
    )
    .await?;

    Ok(json.filter(|json| {
        !blank(json) && json.get("id").and_then(Value::as_str) == Some(uri.as_str())
    }))
}

pub fn collection_page_items(collection: &Value) -> Option<&Value> {
    match collection.get("type").and_then(Value::as_str) {
        Some("Collection" | "CollectionPage") => collection.get("items"),
        Some("OrderedCollection" | "OrderedCollectionPage") => collection.get("orderedItems"),
        _ => None,
    }
}

pub async fn fetch_collection_page(
    collection_or_uri: &Value,
    reference_uri: Option<&str>,
    date: &str,
    environment: &crate::app::lib::request::Environment,
    signer: Option<crate::app::lib::request::Signer<'_>>,
    body_limit: usize,
) -> Result<Option<Value>, FetchError> {
    if collection_or_uri.is_object() {
        return Ok(Some(collection_or_uri.clone()));
    }
    let uri = collection_or_uri.as_str();
    if let Some(reference) = reference_uri {
        if non_matching_uri_hosts(reference, uri).unwrap_or(true) {
            return Ok(None);
        }
    }
    let Some(uri) = uri else { return Ok(None) };
    fetch_resource_without_id_validation(
        uri,
        RaiseOnError::Temporary,
        date,
        environment,
        signer,
        body_limit,
    )
    .await
}

pub async fn collection_items(
    collection_or_uri: &Value,
    max_pages: Option<usize>,
    max_items: Option<usize>,
    reference_uri: Option<&str>,
    date: &str,
    environment: &crate::app::lib::request::Environment,
    signer: Option<crate::app::lib::request::Signer<'_>>,
) -> Result<Option<(Vec<Value>, usize)>, FetchError> {
    let fetch = |target: Value| async move {
        fetch_collection_page(
            &target,
            reference_uri,
            date,
            environment,
            signer,
            crate::app::lib::request::DEFAULT_BODY_LIMIT,
        )
        .await
    };

    let Some(mut collection) = fetch(collection_or_uri.clone()).await? else {
        return Ok(None);
    };
    if !collection.is_object() {
        return Ok(None);
    }

    if collection.get("first").is_some_and(|first| !blank(first)) {
        let first = collection.get("first").cloned().unwrap_or(Value::Null);
        let Some(next) = fetch(first).await? else {
            return Ok(None);
        };
        collection = next;
    }
    if !collection.is_object() {
        return Ok(None);
    }

    let mut items: Vec<Value> = Vec::new();
    let mut pages = 1usize;
    loop {
        if !collection.is_object() {
            break;
        }
        items.extend(as_array(
            collection_page_items(&collection).unwrap_or(&Value::Null),
        ));

        if max_items.is_some_and(|limit| items.len() >= limit) {
            break;
        }
        if max_pages.is_some_and(|limit| pages >= limit) {
            break;
        }

        let next = collection.get("next").cloned().unwrap_or(Value::Null);
        if blank(&next) {
            break;
        }
        match fetch(next).await? {
            Some(page) => collection = page,
            None => break,
        }
        pages += 1;
    }

    Ok(Some((items, pages)))
}

pub fn canonicalize(json: &Value, loader: &dyn DocumentLoader) -> Result<String, JsonLdError> {
    to_rdf::canonicalize(
        json,
        loader,
        Options {
            safe: true,
            ..Options::default()
        },
    )
}

pub async fn compact_detached(
    json: &Value,
    loader: &dyn DocumentLoader,
) -> Result<Value, JsonLdError> {
    let json = json.clone();
    let loader = loader.boxed();
    crate::app::lib::request::detached(move || compact(&json, &*loader)).await
}

pub fn compact(json: &Value, loader: &dyn DocumentLoader) -> Result<Value, JsonLdError> {
    let mut stripped = json.clone();
    if let Some(object) = stripped.as_object_mut() {
        object.shift_remove("signature");
    }

    let full_context = crate::app::lib::activitypub::full_context();
    let mut compacted =
        jsonld_compact::compact_document(&stripped, &full_context, loader, Options::default())?;

    if let Some(object) = compacted.as_object_mut() {
        object.insert(
            "signature".to_owned(),
            json.get("signature").cloned().unwrap_or(Value::Null),
        );
    }
    Ok(compacted)
}

#[derive(Clone)]
pub struct RemoteContextLoader {
    pub date: String,
    pub environment: crate::app::lib::request::Environment,
    pub body_limit: usize,
    pub cache: std::sync::Arc<dyn ContextCache>,
}

pub trait ContextCache: Send + Sync {
    fn read(&self, key: &str) -> Option<String>;
    fn write(&self, key: &str, body: &str);
}

pub fn context_cache_key(url: &str) -> String {
    format!("jsonld:context:{url}")
}

pub const CONTEXT_CACHE_EXPIRES_IN_SECONDS: u64 = 30 * 24 * 60 * 60;

impl DocumentLoader for RemoteContextLoader {
    fn load(&self, url: &str) -> Result<Value, JsonLdError> {
        let key = context_cache_key(url);
        if let Some(cached) = self.cache.read(&key) {
            return serde_json::from_str(&cached)
                .map_err(|error| JsonLdError::JsonParse(error.to_string()));
        }

        let mut request = crate::app::lib::request::PreparedRequest::new(
            "get",
            url,
            &self.date,
            None,
            &self.environment,
        )
        .map_err(|error| JsonLdError::LoadingDocumentFailed(format!("{error:?}")))?;
        request.add_headers("Accept", "application/ld+json");
        let mut response = request
            .perform(None)
            .map_err(|error| JsonLdError::LoadingDocumentFailed(format!("{error:?}")))?;

        if response.code != 200 || response.mime_type().as_deref() != Some("application/ld+json") {
            return Err(JsonLdError::LoadingDocumentFailed(url.to_owned()));
        }

        let body = response
            .body_with_limit(self.body_limit)
            .map_err(|error| JsonLdError::LoadingDocumentFailed(format!("{error:?}")))?;
        let body = String::from_utf8_lossy(&body).into_owned();
        self.cache.write(&key, &body);

        serde_json::from_str(&body).map_err(|error| JsonLdError::JsonParse(error.to_string()))
    }

    fn boxed(&self) -> Box<dyn DocumentLoader> {
        Box::new(self.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn equals_or_includes_searches_arrays_and_compares_otherwise() {
        assert!(equals_or_includes(&json!(["a", "b"]), &json!("a")));
        assert!(!equals_or_includes(&json!(["a"]), &json!("z")));
        assert!(equals_or_includes(&json!("a"), &json!("a")));

        assert!(equals_or_includes(&Value::Null, &Value::Null));
    }

    #[test]
    fn as_array_and_first_of_value_handle_nil_and_empty() {
        assert_eq!(as_array(&Value::Null), Vec::<Value>::new());
        assert_eq!(as_array(&json!("a")), vec![json!("a")]);
        assert_eq!(as_array(&json!(["a"])), vec![json!("a")]);

        assert_eq!(first_of_value(&json!([])), Value::Null);
        assert_eq!(first_of_value(&json!(["a", "b"])), json!("a"));
        assert_eq!(first_of_value(&json!("a")), json!("a"));
    }

    #[test]
    fn value_or_id_reads_the_id_of_an_object() {
        assert_eq!(value_or_id(&json!("x")), Some(json!("x")));
        assert_eq!(value_or_id(&Value::Null), Some(Value::Null));
        assert_eq!(value_or_id(&json!({"id": "x"})), Some(json!("x")));
        assert_eq!(value_or_id(&json!({})), Some(Value::Null));
    }

    #[test]
    fn an_uppercase_scheme_is_unsupported() {
        assert!(!unsupported_uri_scheme(Some("https://example.com")));
        assert!(unsupported_uri_scheme(Some("HTTPS://example.com")));
        assert!(unsupported_uri_scheme(Some("ftp://example.com")));
        assert!(unsupported_uri_scheme(None));
    }

    #[test]
    fn hosts_compare_case_insensitively_but_without_idna() {
        assert_eq!(
            non_matching_uri_hosts("https://example.com/a", Some("https://EXAMPLE.com/b")),
            Some(false)
        );
        assert_eq!(
            non_matching_uri_hosts("https://example.com/a", Some("https://other.example/b")),
            Some(true)
        );

        assert_eq!(
            non_matching_uri_hosts(
                "https://exämple.com/a",
                Some("https://xn--exmple-cua.com/b")
            ),
            Some(true)
        );
    }

    #[test]
    fn a_missing_mime_type_counts_as_html() {
        let links = json!([
            { "href": "https://example.com/h" },
            { "href": "https://example.com/v", "mimeType": "video/mp4" }
        ]);

        assert_eq!(
            url_to_href(&links, Some("text/html")),
            json!("https://example.com/h")
        );
        assert_eq!(
            url_to_href(&links, Some("video/mp4")),
            json!("https://example.com/v")
        );
        assert_eq!(url_to_href(&links, Some("image/png")), Value::Null);
    }

    #[test]
    fn jsonld_limits_match_the_node_budget() {
        let object = |count: usize| {
            Value::Object(
                (0..count)
                    .map(|index| (format!("k{index}"), json!(index)))
                    .collect(),
            )
        };
        assert!(jsonld_within_limits(&json!(vec![1; 999])));
        assert!(!jsonld_within_limits(&json!(vec![1; 1000])));
        assert!(jsonld_within_limits(&json!({"a": vec![1; 998]})));
        assert!(!jsonld_within_limits(&json!({"a": vec![1; 999]})));
        assert!(jsonld_within_limits(&object(999)));
        assert!(!jsonld_within_limits(&object(1000)));
        assert!(jsonld_within_limits(&json!([[[]]])));
        assert!(!jsonld_within_limits(&json!({"x": {"@graph": []}})));
        assert!(jsonld_within_limits(&json!({"x": "@graph"})));
    }

    #[test]
    fn unsupported_features_are_found_at_any_depth() {
        assert!(unsupported_jsonld_features(&json!({"@graph": []})));
        assert!(unsupported_jsonld_features(&json!({"a": {"@reverse": 1}})));
        assert!(unsupported_jsonld_features(&json!([{"@included": 1}])));

        assert!(!unsupported_jsonld_features(&json!({"a": ["@graph"]})));
        assert!(!unsupported_jsonld_features(&json!({"id": "x"})));
    }
}
