use crate::vendor::ruby_string::is_blank;
use axum::body::to_bytes;
use axum::extract::Request;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::http::HeaderValue;
use axum::response::Response;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use std::collections::HashMap;

use crate::error::AppError;

pub fn cache_control(max_age: Option<i64>, public: bool, must_revalidate: bool) -> String {
    let mut options: Vec<String> = Vec::new();
    if let Some(max_age) = max_age {
        options.push(format!("max-age={max_age}"));
    }
    options.push(if public { "public" } else { "private" }.to_owned());
    if must_revalidate {
        options.push("must-revalidate".to_owned());
    }
    options.join(", ")
}

pub fn expires_in(response: &mut Response, seconds: i64, public: bool) {
    let value = cache_control(Some(seconds), public, false);
    if let Ok(value) = HeaderValue::from_str(&value) {
        response.headers_mut().insert(CACHE_CONTROL, value);
    }
}

/// `ActionDispatch::Http::UploadedFile`: a file part, in the temp file Rack wrote it to.
#[derive(Debug, Clone)]
pub struct UploadedFile {
    pub original_filename: String,
    pub content_type: String,
    pub tempfile: std::sync::Arc<tempfile::NamedTempFile>,
    pub size: u64,
}

impl UploadedFile {
    pub fn path(&self) -> &std::path::Path {
        self.tempfile.path()
    }

    pub async fn read(&self) -> std::io::Result<Vec<u8>> {
        tokio::fs::read(self.path()).await
    }
}

impl PartialEq for UploadedFile {
    fn eq(&self, other: &Self) -> bool {
        self.path() == other.path()
    }
}

impl Eq for UploadedFile {}

#[derive(Debug, Clone, Default)]
pub struct Parameters {
    pub value: Map<String, Value>,
    pub files: Vec<(String, UploadedFile)>,
}

impl Parameters {
    pub fn from_query(query: Option<&str>) -> Result<Self, AppError> {
        Ok(Self {
            value: deep_munge(parse(query.unwrap_or_default())?),
            files: Vec::new(),
        })
    }

    pub fn query_strings(query: Option<&str>) -> Result<HashMap<String, String>, AppError> {
        Self::from_query(query).map(|params| params.strings())
    }

    pub async fn from_request(mut request: Request) -> Result<Self, AppError> {
        let query = request.uri().query().unwrap_or_default().to_owned();
        let path = request.uri().path().to_owned();
        let method = request.method().as_str().to_owned();
        let content_type = request
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_owned();

        if content_type.starts_with("multipart/form-data") {
            let form = crate::vendor::rack::multipart_form(&mut request).await;
            let form = form
                .as_ref()
                .as_ref()
                .map_err(|error| AppError::InvalidParameter(error.clone()))?;
            return Self::from_form(form, &query);
        }

        let bytes = to_bytes(request.into_body(), crate::vendor::rack::MAX_BUFFERED_BODY)
            .await
            .map_err(|error| AppError::InvalidParameter(error.to_string()))?;
        let mut body = body_parameters(&content_type, &bytes)?;

        if crate::config::mime_types::symbol_for(&content_type) == Some("json") {
            wrap_json_parameters(&mut body, &path, &method);
        }

        let mut merged = deep_munge(body);
        for (key, value) in deep_munge(parse(&query)?) {
            merged.insert(key, value);
        }

        Ok(Self {
            value: merged,
            files: Vec::new(),
        })
    }

    pub fn from_form(form: &crate::vendor::rack::Form, query: &str) -> Result<Self, AppError> {
        Ok(Self {
            files: form.files.clone(),
            ..Self::from_body("", form.query().as_bytes(), query)?
        })
    }

    pub fn from_body(content_type: &str, body: &[u8], query: &str) -> Result<Self, AppError> {
        let mut merged = deep_munge(body_parameters(content_type, body)?);
        for (key, value) in deep_munge(parse(query)?) {
            merged.insert(key, value);
        }
        Ok(Self {
            value: merged,
            files: Vec::new(),
        })
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.value.get(key).filter(|value| !value.is_null())
    }

    pub fn dig(&self, path: &[&str]) -> Option<&Value> {
        let mut current = self.value.get(*path.first()?)?;
        for part in &path[1..] {
            current = current.as_object()?.get(*part)?;
        }
        (!current.is_null()).then_some(current)
    }

    pub fn string(&self, key: &str) -> Option<String> {
        self.get(key).and_then(to_param_string)
    }

    /// `params.dig(*path)` as a string param.
    pub fn dig_string(&self, path: &[&str]) -> Option<String> {
        self.dig(path).and_then(to_param_string)
    }

    /// The non-blank ids of the array at `path`, `to_i`'d; `None` when it is not an array.
    pub fn dig_ids(&self, path: &[&str]) -> Option<Vec<i64>> {
        let Value::Array(items) = self.dig(path)? else {
            return None;
        };
        Some(
            items
                .iter()
                .filter_map(to_param_string)
                .filter(|value| !value.is_empty())
                .map(|value| crate::vendor::ruby_coerce::to_i(&value))
                .collect(),
        )
    }

    pub fn present_string(&self, key: &str) -> Option<String> {
        self.string(key).filter(|value| !is_blank(value))
    }

    pub fn bool(&self, key: &str) -> Option<bool> {
        self.get(key)
            .and_then(crate::vendor::active_model::cast_json)
    }

    pub fn array(&self, key: &str) -> Vec<String> {
        param_list(self.get(key))
    }

    pub fn require(&self, key: &str) -> Result<&Value, AppError> {
        self.get(key)
            .filter(|value| match value {
                Value::String(text) => !text.is_empty(),
                Value::Array(items) => !items.is_empty(),
                Value::Object(map) => !map.is_empty(),
                _ => true,
            })
            .ok_or_else(|| parameter_missing(key))
    }

    pub fn require_string(&self, key: &str) -> Result<String, AppError> {
        self.require(key)
            .and_then(|value| to_param_string(value).ok_or_else(|| parameter_missing(key)))
    }

    pub fn file(&self, key: &str) -> Option<&UploadedFile> {
        self.files
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, file)| file)
    }

    pub fn deserialize<T: DeserializeOwned>(&self) -> Result<T, AppError> {
        serde_json::from_value(Value::Object(self.value.clone()))
            .map_err(|error| AppError::InvalidParameter(error.to_string()))
    }

    pub fn strings(&self) -> HashMap<String, String> {
        self.value
            .iter()
            .filter_map(|(key, value)| to_param_string(value).map(|value| (key.clone(), value)))
            .collect()
    }
}

fn wrap_json_parameters(parameters: &mut Map<String, Value>, path: &str, method: &str) {
    let Some(route) = crate::config::recognize_path(path, method) else {
        return;
    };
    let Some(controller) = route.get("controller") else {
        return;
    };
    let Ok(index) = crate::vendor::params_wrapper_data::WRAPPERS
        .binary_search_by(|entry| entry.0.cmp(controller))
    else {
        return;
    };
    let (_, name, included) = crate::vendor::params_wrapper_data::WRAPPERS[index];
    if parameters.contains_key(name) {
        return;
    }
    let wrapped = parameters
        .iter()
        .filter(|(key, _)| match included {
            Some(attributes) => attributes.contains(&key.as_str()),
            None => !matches!(key.as_str(), "authenticity_token" | "_method" | "utf8"),
        })
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    parameters.insert(name.to_owned(), Value::Object(wrapped));
}

fn body_parameters(content_type: &str, bytes: &[u8]) -> Result<Map<String, Value>, AppError> {
    if content_type.starts_with("application/json") {
        if bytes.is_empty() {
            return Ok(Map::new());
        }
        let parsed: Value = serde_json::from_slice(bytes)
            .map_err(|error| AppError::InvalidParameter(error.to_string()))?;
        return Ok(match parsed {
            Value::Object(map) => map,
            other => {
                let mut map = Map::new();
                map.insert("_json".to_owned(), other);
                map
            }
        });
    }
    parse(&String::from_utf8_lossy(bytes))
}

pub fn parameter_missing(key: &str) -> AppError {
    AppError::InvalidParameter(format!(
        "param is missing or the value is empty or invalid: {key}"
    ))
}

fn parse(query: &str) -> Result<Map<String, Value>, AppError> {
    crate::vendor::rack::parse_nested_query(query)
        .map(object)
        .map_err(|error| AppError::InvalidParameter(format!("{error:?}")))
}

fn object(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

/// A `key: []` param: the strings of an array, or a lone scalar as one.
pub fn param_list(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::Array(items)) => items.iter().filter_map(to_param_string).collect(),
        Some(value) => to_param_string(value).into_iter().collect(),
        None => Vec::new(),
    }
}

pub fn to_param_string(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Bool(flag) => Some(flag.to_string()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

pub fn deep_munge(map: Map<String, Value>) -> Map<String, Value> {
    map.into_iter()
        .map(|(key, value)| (key, munge(value)))
        .collect()
}

fn munge(value: Value) -> Value {
    match value {
        Value::Array(items) => Value::Array(
            items
                .into_iter()
                .filter(|item| !item.is_null())
                .map(munge)
                .collect(),
        ),
        Value::Object(map) => Value::Object(deep_munge(map)),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_array_of_only_blanks_is_munged_down_to_an_empty_array() {
        let params = Parameters::from_query(Some("a[]&a[]=1&b[]")).unwrap();
        assert_eq!(params.array("a"), vec!["1".to_owned()]);
        assert_eq!(params.array("b"), Vec::<String>::new());
    }

    #[test]
    fn require_rejects_absent_and_empty_values_with_the_rails_message() {
        let params = Parameters::from_query(Some("name=&other=x")).unwrap();
        assert_eq!(
            params.require("name").unwrap_err().to_string(),
            "param is missing or the value is empty or invalid: name"
        );
        assert_eq!(
            params.require("missing").unwrap_err().to_string(),
            "param is missing or the value is empty or invalid: missing"
        );
        assert_eq!(params.require_string("other").unwrap(), "x");
    }

    #[tokio::test]
    async fn a_file_field_left_empty_is_not_a_parameter() {
        let boundary = "x";
        let body = format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"site[title]\"\r\n\r\nTitle\r\n\
             --{boundary}\r\nContent-Disposition: form-data; name=\"site[mascot]\"; filename=\"\"\r\n\
             Content-Type: application/octet-stream\r\n\r\n\r\n\
             --{boundary}\r\nContent-Disposition: form-data; name=\"site[favicon]\"; filename=\"f.png\"\r\n\
             Content-Type: image/png\r\n\r\npng\r\n\
             --{boundary}--\r\n"
        );
        let request = axum::http::Request::builder()
            .method("POST")
            .uri("/")
            .header(
                CONTENT_TYPE,
                format!("multipart/form-data; boundary={boundary}"),
            )
            .body(axum::body::Body::from(body))
            .unwrap();
        let params = Parameters::from_request(request).await.unwrap();

        assert_eq!(
            params.dig(&["site", "title"]),
            Some(&Value::String("Title".to_owned()))
        );
        let names: Vec<&str> = params.files.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, vec!["site[favicon]"]);
    }

    #[test]
    fn a_pair_without_a_value_reads_as_absent() {
        let params = Parameters::from_query(Some("domain")).unwrap();
        assert_eq!(params.get("domain"), None);
        assert_eq!(params.string("domain"), None);
    }

    #[test]
    fn the_options_follow_the_rails_order() {
        assert_eq!(cache_control(Some(180), true, false), "max-age=180, public");
        assert_eq!(cache_control(Some(0), false, false), "max-age=0, private");
        assert_eq!(
            cache_control(Some(0), false, true),
            "max-age=0, private, must-revalidate"
        );
        assert_eq!(cache_control(None, true, false), "public");
    }

    #[test]
    fn json_parameters_use_the_resolved_controller_wrapper() {
        let mut params = serde_json::from_value::<Map<String, Value>>(serde_json::json!({
            "text": "hello",
            "unexpected": true
        }))
        .unwrap();
        wrap_json_parameters(&mut params, "/api/v1/statuses", "POST");
        assert_eq!(params["text"], "hello");
        assert_eq!(params["unexpected"], true);
        assert_eq!(params["status"]["text"], "hello");
        assert!(params["status"].get("unexpected").is_none());

        let mut media = serde_json::from_value::<Map<String, Value>>(serde_json::json!({
            "description": "image"
        }))
        .unwrap();
        wrap_json_parameters(&mut media, "/api/v2/media", "POST");
        assert_eq!(media["medium"]["description"], "image");
    }
}
