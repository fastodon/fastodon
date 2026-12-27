use axum::body::{to_bytes, Body};
use axum::extract::Request;
use axum::http::header::{CACHE_CONTROL, CONTENT_LENGTH, CONTENT_TYPE, ETAG, IF_NONE_MATCH};
use axum::http::{HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

pub const HTTP_STATUS_CODES: [(u16, &str); 9] = [
    (400, "Bad Request"),
    (403, "Forbidden"),
    (404, "Not Found"),
    (406, "Not Acceptable"),
    (410, "Gone"),
    (422, "Unprocessable Content"),
    (429, "Too Many Requests"),
    (500, "Internal Server Error"),
    (503, "Service Unavailable"),
];

pub fn http_status_message(code: u16) -> &'static str {
    HTTP_STATUS_CODES
        .iter()
        .find(|(status, _)| *status == code)
        .map(|(_, message)| *message)
        .unwrap_or_else(|| {
            StatusCode::from_u16(code)
                .ok()
                .and_then(|status| status.canonical_reason())
                .unwrap_or_default()
        })
}

pub const DEFAULT_CACHE_CONTROL: &str = "max-age=0, private, must-revalidate";
pub const NO_CACHE_CONTROL: &str = "no-cache";

/// The largest request read whole: a 99 MB video (`MediaAttachment::VIDEO_LIMIT`) with its form.
/// Mastodon leaves the limit to nginx, whose `client_max_body_size` is 99m.
pub const MAX_BUFFERED_BODY: usize = 100 * 1024 * 1024;

/// `Multipart::from_request` up to `MAX_BUFFERED_BODY`: on its own it stops at axum's 2 MB.
pub async fn multipart(
    request: Request,
) -> Result<axum::extract::Multipart, axum::extract::multipart::MultipartRejection> {
    use axum::extract::FromRequest;
    use tower::{Layer, ServiceExt};

    let extract = tower::service_fn(|request: Request| async move {
        Ok::<_, std::convert::Infallible>(
            axum::extract::Multipart::from_request(request, &()).await,
        )
    });
    match axum::extract::DefaultBodyLimit::max(MAX_BUFFERED_BODY)
        .layer(extract)
        .oneshot(request)
        .await
    {
        Ok(multipart) => multipart,
        Err(never) => match never {},
    }
}

pub const METHOD_OVERRIDE_PARAM_KEY: &str = "_method";

pub const HTTP_METHOD_OVERRIDE_HEADER: &str = "x-http-method-override";

pub const OVERRIDABLE_HTTP_METHODS: [&str; 9] = [
    "GET", "HEAD", "PUT", "POST", "DELETE", "OPTIONS", "PATCH", "LINK", "UNLINK",
];

/// The first value of the response header `name`, matched without regard to case.
pub fn header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
}

pub fn media_type(headers: &axum::http::HeaderMap) -> Option<String> {
    let value = headers.get(CONTENT_TYPE)?.to_str().ok()?;
    let base = value.split(';').next()?.trim();
    if base.is_empty() {
        return None;
    }
    Some(base.to_ascii_lowercase())
}

/// `Rack::Request#POST` parses only form bodies.
pub fn parses_body(media_type: Option<&str>) -> bool {
    match media_type {
        None => true,
        Some(value) => matches!(
            value,
            "application/x-www-form-urlencoded"
                | "multipart/form-data"
                | "multipart/related"
                | "multipart/mixed"
        ),
    }
}

pub fn is_multipart(media_type: Option<&str>) -> bool {
    matches!(
        media_type,
        Some("multipart/form-data" | "multipart/related" | "multipart/mixed")
    )
}

fn declared_length(headers: &axum::http::HeaderMap) -> Option<usize> {
    headers
        .get(CONTENT_LENGTH)?
        .to_str()
        .ok()?
        .trim()
        .parse()
        .ok()
}

fn buffers_body(media_type: Option<&str>, headers: &axum::http::HeaderMap) -> bool {
    parses_body(media_type)
        && declared_length(headers).is_none_or(|length| length <= MAX_BUFFERED_BODY)
}

fn overridden_method(value: &str) -> Option<Method> {
    let candidate = value.to_ascii_uppercase();
    if !OVERRIDABLE_HTTP_METHODS.contains(&candidate.as_str()) {
        return None;
    }
    Method::from_bytes(candidate.as_bytes()).ok()
}

fn urlencoded_override(body: &[u8]) -> Option<String> {
    let body = std::str::from_utf8(body).ok()?;
    match parse_nested_query(body).ok()? {
        serde_json::Value::Object(params) => match params.get(METHOD_OVERRIDE_PARAM_KEY) {
            Some(serde_json::Value::String(value)) => Some(value.clone()),
            _ => None,
        },
        _ => None,
    }
}

/// `Rack::Multipart::Parser::BUFFERED_UPLOAD_BYTESIZE_LIMIT`, over the text parts' bodies.
const BUFFERED_UPLOAD_BYTESIZE_LIMIT: usize = 16 * 1024 * 1024;

/// A multipart body as Rack's parser leaves it: text parts in memory, file parts in temp files.
#[derive(Debug, Default)]
pub struct Form {
    pub fields: Vec<(String, String)>,
    pub files: Vec<(String, crate::vendor::action_controller::UploadedFile)>,
}

impl Form {
    /// The last text part called `name`, as Rack puts it in the params.
    pub fn field(&self, name: &str) -> Option<&str> {
        self.fields
            .iter()
            .rev()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    /// The text parts as a form-urlencoded body.
    pub fn query(&self) -> String {
        self.fields
            .iter()
            .map(|(name, value)| {
                format!(
                    "{}={}",
                    crate::vendor::hex::url_encode(name),
                    crate::vendor::hex::url_encode(value)
                )
            })
            .collect::<Vec<_>>()
            .join("&")
    }
}

/// `Rack::Request#POST` for a multipart body: parsed once, as it streams in, and kept in the
/// request with its error, as Rack keeps `rack.request.form_hash` and `rack.request.form_error`.
pub async fn multipart_form(request: &mut Request) -> std::sync::Arc<Result<Form, String>> {
    if let Some(form) = request
        .extensions()
        .get::<std::sync::Arc<Result<Form, String>>>()
    {
        return form.clone();
    }
    let mut body = Request::new(std::mem::take(request.body_mut()));
    *body.headers_mut() = request.headers().clone();
    let form = std::sync::Arc::new(parse_multipart(body).await);
    request.extensions_mut().insert(form.clone());
    form
}

async fn parse_multipart(request: Request) -> Result<Form, String> {
    use tokio::io::AsyncWriteExt as _;

    let mut multipart = multipart(request)
        .await
        .map_err(|error| error.to_string())?;
    let mut form = Form::default();
    let mut retained = 0;
    while let Some(mut field) = multipart
        .next_field()
        .await
        .map_err(|error| error.to_string())?
    {
        let name = field.name().unwrap_or_default().to_owned();
        match field.file_name().map(str::to_owned) {
            // "filename is blank which means no file has been selected": the part is left out.
            Some(original_filename) if original_filename.is_empty() => {}
            Some(original_filename) => {
                let content_type = field
                    .content_type()
                    .unwrap_or("application/octet-stream")
                    .to_owned();
                let tempfile = tempfile::NamedTempFile::new().map_err(|error| error.to_string())?;
                let mut file = tokio::fs::File::from_std(
                    tempfile
                        .as_file()
                        .try_clone()
                        .map_err(|error| error.to_string())?,
                );
                let mut size = 0;
                while let Some(chunk) = field.chunk().await.map_err(|error| error.to_string())? {
                    size += chunk.len() as u64;
                    file.write_all(&chunk)
                        .await
                        .map_err(|error| error.to_string())?;
                }
                file.flush().await.map_err(|error| error.to_string())?;
                form.files.push((
                    name,
                    crate::vendor::action_controller::UploadedFile {
                        original_filename,
                        content_type,
                        tempfile: std::sync::Arc::new(tempfile),
                        size,
                    },
                ));
            }
            None => {
                let mut value = Vec::new();
                while let Some(chunk) = field.chunk().await.map_err(|error| error.to_string())? {
                    retained += chunk.len();
                    if retained > BUFFERED_UPLOAD_BYTESIZE_LIMIT {
                        return Err("multipart data over retained size limit".to_owned());
                    }
                    value.extend_from_slice(&chunk);
                }
                form.fields
                    .push((name, String::from_utf8_lossy(&value).into_owned()));
            }
        }
    }
    Ok(form)
}

pub async fn method_override(mut request: Request, next: Next) -> Response {
    if request.method() != Method::POST {
        return next.run(request).await;
    }

    let media_type = media_type(request.headers());
    let from_body = if is_multipart(media_type.as_deref()) {
        multipart_form(&mut request)
            .await
            .as_ref()
            .as_ref()
            .ok()
            .and_then(|form| form.field(METHOD_OVERRIDE_PARAM_KEY))
            .map(str::to_owned)
    } else if buffers_body(media_type.as_deref(), request.headers()) {
        let (parts, body) = request.into_parts();
        let Ok(bytes) = to_bytes(body, MAX_BUFFERED_BODY).await else {
            return StatusCode::BAD_REQUEST.into_response();
        };
        request = Request::from_parts(parts, Body::from(bytes.clone()));
        urlencoded_override(&bytes)
    } else {
        None
    };
    let candidate = match from_body {
        Some(value) => Some(value),
        None => request
            .headers()
            .get(HTTP_METHOD_OVERRIDE_HEADER)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned),
    };
    if let Some(method) = candidate.as_deref().and_then(overridden_method) {
        *request.method_mut() = method;
    }

    next.run(request).await
}

pub const RUNTIME_HEADER_NAME: &str = "x-runtime";

pub async fn runtime(request: Request, next: Next) -> Response {
    let started = std::time::Instant::now();
    let mut response = next.run(request).await;
    if !response.headers().contains_key(RUNTIME_HEADER_NAME) {
        let elapsed = format!("{:.6}", started.elapsed().as_secs_f64());
        if let Ok(value) = HeaderValue::from_str(&elapsed) {
            response.headers_mut().insert(RUNTIME_HEADER_NAME, value);
        }
    }
    response
}

pub async fn head(request: Request, next: Next) -> Response {
    let is_head = request.method() == Method::HEAD;
    let mut response = next.run(request).await;
    if is_head {
        *response.body_mut() = Body::empty();
    }
    response
}

pub fn etag_status(status: StatusCode) -> bool {
    status == StatusCode::OK || status == StatusCode::CREATED
}

pub fn digest_body(body: &[u8]) -> Option<String> {
    if body.is_empty() {
        return None;
    }
    Some(crate::vendor::hex::lower(&openssl::sha::sha256(body)[..16]))
}

pub fn entity_tag(digest: &str) -> String {
    format!("W/\"{digest}\"")
}

pub async fn etag(request: Request, next: Next) -> Response {
    let conditional = matches!(request.method(), &Method::GET | &Method::HEAD);
    let if_none_match = request
        .headers()
        .get(IF_NONE_MATCH)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);

    let response = next.run(request).await;
    let (mut parts, body) = response.into_parts();

    let skip = parts.headers.contains_key(ETAG) || parts.headers.contains_key("last-modified");
    let bytes = match to_bytes(body, MAX_BUFFERED_BODY).await {
        Ok(bytes) => bytes,
        Err(_) => return Response::from_parts(parts, Body::empty()),
    };

    let mut digest = None;
    if etag_status(parts.status) && !skip {
        digest = digest_body(&bytes);
        if let Some(digest) = digest.as_deref() {
            if let Ok(value) = HeaderValue::from_str(&entity_tag(digest)) {
                parts.headers.insert(ETAG, value);
            }
        }
    }

    if !parts.headers.contains_key(CACHE_CONTROL) {
        let control = if digest.is_some() {
            DEFAULT_CACHE_CONTROL
        } else {
            NO_CACHE_CONTROL
        };
        parts
            .headers
            .insert(CACHE_CONTROL, HeaderValue::from_static(control));
    }

    if conditional && parts.status == StatusCode::OK && fresh(if_none_match.as_deref(), &parts) {
        parts.status = StatusCode::NOT_MODIFIED;
        parts.headers.remove(CONTENT_TYPE);
        parts.headers.remove(CONTENT_LENGTH);
        return Response::from_parts(parts, Body::empty());
    }

    Response::from_parts(parts, Body::from(bytes))
}

pub const PARAM_DEPTH_LIMIT: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueryError {
    ParameterType(String),
    TooDeep,
}

fn percent_decode(value: &str, plus_as_space: bool, strict: bool) -> Option<Vec<u8>> {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        let escaped = || {
            Some((
                crate::vendor::hex::digit(*bytes.get(index + 1)?)?,
                crate::vendor::hex::digit(*bytes.get(index + 2)?)?,
            ))
        };
        match byte {
            b'%' => match escaped() {
                Some((high, low)) => {
                    out.push(high << 4 | low);
                    index += 3;
                    continue;
                }
                None if strict => return None,
                None => out.push(byte),
            },
            b'+' if plus_as_space => out.push(b' '),
            _ => out.push(byte),
        }
        index += 1;
    }
    Some(out)
}

pub fn unescape(value: &str) -> String {
    String::from_utf8_lossy(&percent_decode(value, true, false).unwrap_or_default()).into_owned()
}

pub fn unescape_path(value: &str) -> String {
    String::from_utf8_lossy(&percent_decode(value, false, false).unwrap_or_default()).into_owned()
}

pub fn unescape_strict(value: &str, plus_as_space: bool) -> Option<String> {
    String::from_utf8(percent_decode(value, plus_as_space, true)?).ok()
}

pub fn query_pairs(qs: &str) -> Vec<(String, Option<String>)> {
    let mut pairs = Vec::new();
    for chunk in split_on_separator(qs) {
        if chunk.is_empty() {
            continue;
        }
        match chunk.split_once('=') {
            Some((key, value)) => pairs.push((unescape(key), Some(unescape(value)))),
            None => pairs.push((unescape(chunk), None)),
        }
    }
    pairs
}

fn split_on_separator(qs: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let bytes = qs.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'&' {
            out.push(&qs[start..index]);
            index += 1;
            while index < bytes.len() && bytes[index] == b' ' {
                index += 1;
            }
            start = index;
            continue;
        }
        index += 1;
    }
    out.push(&qs[start..]);
    out
}

pub fn parse_nested_query(qs: &str) -> Result<serde_json::Value, QueryError> {
    let mut params = serde_json::Map::new();
    for (key, value) in query_pairs(qs) {
        normalize_params(&mut params, Some(&key), value.as_deref(), 0)?;
    }
    Ok(serde_json::Value::Object(params))
}

enum Normalized {
    Params,
    Value(serde_json::Value),
    Nil,
}

fn scalar(value: Option<&str>) -> serde_json::Value {
    match value {
        Some(value) => serde_json::Value::String(value.to_owned()),
        None => serde_json::Value::Null,
    }
}

fn index_from(name: &str, needle: char, start_char: usize) -> Option<usize> {
    name.char_indices()
        .skip(start_char)
        .find(|(_, character)| *character == needle)
        .map(|(index, _)| index)
}

fn normalize_params(
    params: &mut serde_json::Map<String, serde_json::Value>,
    name: Option<&str>,
    value: Option<&str>,
    depth: usize,
) -> Result<Normalized, QueryError> {
    if depth >= PARAM_DEPTH_LIMIT {
        return Err(QueryError::TooDeep);
    }

    let (key, after) = match name {
        None => (String::new(), String::new()),
        Some(name) if depth == 0 => match index_from(name, '[', 1) {
            Some(start) => (name[..start].to_owned(), name[start..].to_owned()),
            None => (name.to_owned(), String::new()),
        },
        Some(name) if name.starts_with("[]") => ("[]".to_owned(), name[2..].to_owned()),
        Some(name) if name.starts_with('[') && index_from(name, ']', 1).is_some() => {
            let start = index_from(name, ']', 1).expect("checked above");
            (name[1..start].to_owned(), name[start + 1..].to_owned())
        }
        Some(name) => (name.to_owned(), String::new()),
    };

    if key.is_empty() {
        return Ok(Normalized::Nil);
    }

    if after.is_empty() {
        if key == "[]" && depth != 0 {
            return Ok(Normalized::Value(serde_json::Value::Array(vec![scalar(
                value,
            )])));
        }
        params.insert(key, scalar(value));
        return Ok(Normalized::Params);
    }

    if after == "[" {
        params.insert(
            name.expect("a bracket suffix implies a name").to_owned(),
            scalar(value),
        );
        return Ok(Normalized::Params);
    }

    if after == "[]" {
        let entry = params
            .entry(key.clone())
            .or_insert_with(|| serde_json::Value::Array(Vec::new()));
        let serde_json::Value::Array(list) = entry else {
            return Err(QueryError::ParameterType(key));
        };
        list.push(scalar(value));
        return Ok(Normalized::Params);
    }

    if after.starts_with("[]") {
        let child_key = nested_array_child_key(&after);
        let entry = params
            .entry(key.clone())
            .or_insert_with(|| serde_json::Value::Array(Vec::new()));
        let serde_json::Value::Array(list) = entry else {
            return Err(QueryError::ParameterType(key));
        };

        let reuse_last = list
            .last()
            .and_then(serde_json::Value::as_object)
            .is_some_and(|last| !params_hash_has_key(last, &child_key));

        if reuse_last {
            let last = list.last_mut().expect("checked above");
            let mut owned = take_object(last);
            normalize_params(&mut owned, Some(&child_key), value, depth + 1)?;
            *last = serde_json::Value::Object(owned);
        } else {
            let mut child = serde_json::Map::new();
            let outcome = normalize_params(&mut child, Some(&child_key), value, depth + 1)?;
            list.push(match outcome {
                Normalized::Params => serde_json::Value::Object(child),
                Normalized::Value(value) => value,
                Normalized::Nil => serde_json::Value::Null,
            });
        }
        return Ok(Normalized::Params);
    }

    let entry = params
        .entry(key.clone())
        .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()));
    if !entry.is_object() {
        return Err(QueryError::ParameterType(key));
    }
    let mut owned = take_object(entry);
    let outcome = normalize_params(&mut owned, Some(&after), value, depth + 1)?;
    params.insert(
        key,
        match outcome {
            Normalized::Params => serde_json::Value::Object(owned),
            Normalized::Value(value) => value,
            Normalized::Nil => serde_json::Value::Null,
        },
    );
    Ok(Normalized::Params)
}

fn take_object(value: &mut serde_json::Value) -> serde_json::Map<String, serde_json::Value> {
    match value {
        serde_json::Value::Object(map) => std::mem::take(map),
        _ => serde_json::Map::new(),
    }
}

fn nested_array_child_key(after: &str) -> String {
    let bytes = after.as_bytes();
    if bytes.len() >= 4 && bytes[2] == b'[' && after.ends_with(']') {
        let child = &after[3..after.len() - 1];
        if !child.is_empty() && !child.contains('[') && !child.contains(']') {
            return child.to_owned();
        }
    }
    after[2..].to_owned()
}

fn params_hash_has_key(hash: &serde_json::Map<String, serde_json::Value>, key: &str) -> bool {
    if key.contains("[]") {
        return false;
    }
    let mut current: Option<&serde_json::Value> = None;
    for part in key.split(['[', ']']) {
        if part.is_empty() {
            continue;
        }
        let map = match current {
            None => hash,
            Some(serde_json::Value::Object(map)) => map,
            Some(_) => return false,
        };
        match map.get(part) {
            Some(value) => current = Some(value),
            None => return false,
        }
    }
    true
}

fn fresh(if_none_match: Option<&str>, parts: &axum::http::response::Parts) -> bool {
    let Some(if_none_match) = if_none_match else {
        return false;
    };
    parts
        .headers
        .get(ETAG)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|tag| tag == if_none_match)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn multipart_request(body: Vec<u8>) -> Request {
        Request::builder()
            .method(Method::POST)
            .header(CONTENT_TYPE, "multipart/form-data; boundary=B")
            .body(Body::from(body))
            .unwrap()
    }

    /// A phone photo is larger than axum's 2 MB default.
    #[tokio::test]
    async fn a_multipart_form_puts_its_files_on_disk_and_is_parsed_once() {
        let file = vec![b'x'; 3 * 1024 * 1024];
        let mut body =
            b"--B\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.jpg\"\r\n\
Content-Type: image/jpeg\r\n\r\n"
                .to_vec();
        body.extend_from_slice(&file);
        body.extend_from_slice(
            b"\r\n--B\r\nContent-Disposition: form-data; name=\"_method\"\r\n\r\nput\r\n--B--\r\n",
        );
        let mut request = multipart_request(body);
        let parsed = multipart_form(&mut request).await;
        let form = parsed.as_ref().as_ref().unwrap();
        let (name, upload) = &form.files[0];
        assert_eq!((name.as_str(), upload.size), ("file", file.len() as u64));
        assert_eq!(std::fs::read(upload.path()).unwrap(), file);
        assert_eq!(form.field("_method"), Some("put"));
        assert!(std::sync::Arc::ptr_eq(
            &parsed,
            &multipart_form(&mut request).await
        ));
    }

    #[tokio::test]
    async fn text_parts_over_racks_retained_size_limit_are_refused() {
        let mut body = b"--B\r\nContent-Disposition: form-data; name=\"a\"\r\n\r\n".to_vec();
        body.resize(body.len() + BUFFERED_UPLOAD_BYTESIZE_LIMIT + 1, b'x');
        body.extend_from_slice(b"\r\n--B--\r\n");
        let form = multipart_form(&mut multipart_request(body)).await;
        assert_eq!(
            form.as_ref().as_ref().unwrap_err(),
            "multipart data over retained size limit"
        );
    }

    #[test]
    fn the_digest_is_the_first_thirty_two_hex_characters_of_sha256() {
        assert_eq!(
            digest_body(b"hello").as_deref(),
            Some("2cf24dba5fb0a30e26e83b2ac5b9e29e")
        );
        assert_eq!(digest_body(b""), None);
    }

    async fn overridden(
        content_type: Option<&str>,
        header: Option<&str>,
        body: &'static str,
    ) -> String {
        use axum::routing::{get, MethodFilter};
        use tower::ServiceExt;

        let inner = axum::Router::new().route(
            "/",
            get(|| async { "GET" })
                .on(MethodFilter::PATCH, || async { "PATCH" })
                .on(MethodFilter::PUT, || async { "PUT" })
                .on(MethodFilter::DELETE, || async { "DELETE" }),
        );
        let router = axum::Router::new().fallback_service(tower::Layer::layer(
            &axum::middleware::from_fn(method_override),
            inner,
        ));

        let mut request = Request::builder()
            .method(Method::POST)
            .uri("/")
            .header(CONTENT_LENGTH, body.len());
        if let Some(content_type) = content_type {
            request = request.header(CONTENT_TYPE, content_type);
        }
        if let Some(header) = header {
            request = request.header(HTTP_METHOD_OVERRIDE_HEADER, header);
        }
        let response = router
            .oneshot(request.body(Body::from(body)).unwrap())
            .await
            .unwrap();
        if response.status() == StatusCode::METHOD_NOT_ALLOWED {
            return "405".to_owned();
        }
        let bytes = to_bytes(response.into_body(), MAX_BUFFERED_BODY)
            .await
            .unwrap();
        String::from_utf8(bytes.to_vec()).unwrap()
    }

    #[tokio::test]
    async fn head_removes_the_body_without_changing_headers() {
        use axum::body::to_bytes;
        use axum::http::header::CONTENT_LENGTH;
        use tower::ServiceExt;

        let inner = axum::Router::new()
            .fallback(|| async { ([(CONTENT_LENGTH, HeaderValue::from_static("4"))], "body") });
        let router = inner.layer(axum::middleware::from_fn(head));

        let get = router
            .clone()
            .oneshot(Request::get("/missing").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(to_bytes(get.into_body(), 16).await.unwrap(), "body");

        let response = router
            .oneshot(Request::head("/missing").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.headers()[CONTENT_LENGTH], "4");
        assert!(to_bytes(response.into_body(), 16).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_form_post_is_rewritten_to_the_method_it_declares() {
        assert_eq!(
            overridden(
                Some("application/x-www-form-urlencoded"),
                None,
                "_method=patch&a=1"
            )
            .await,
            "PATCH"
        );
        assert_eq!(
            overridden(
                Some("application/x-www-form-urlencoded"),
                None,
                "_method=DELETE"
            )
            .await,
            "DELETE"
        );
        assert_eq!(
            overridden(
                Some("multipart/form-data; boundary=X"),
                None,
                "--X\r\nContent-Disposition: form-data; name=\"_method\"\r\n\r\nput\r\n--X--\r\n"
            )
            .await,
            "PUT"
        );
        assert_eq!(overridden(None, Some("PATCH"), "").await, "PATCH");
        assert_eq!(
            overridden(
                Some("application/json"),
                Some("PATCH"),
                "{\"_method\":\"put\"}"
            )
            .await,
            "PATCH"
        );
    }

    #[tokio::test]
    async fn only_a_post_carrying_a_known_method_is_rewritten() {
        assert_eq!(
            overridden(
                Some("application/x-www-form-urlencoded"),
                None,
                "_method=teapot"
            )
            .await,
            "405"
        );
        assert_eq!(
            overridden(
                Some("application/x-www-form-urlencoded"),
                None,
                "_method[]=patch"
            )
            .await,
            "405"
        );
        assert_eq!(
            overridden(Some("application/json"), None, "{\"_method\":\"patch\"}").await,
            "405"
        );
    }

    #[test]
    fn the_entity_tag_is_weak() {
        assert_eq!(
            entity_tag("2cf24dba5fb0a30e26e83b2ac5b9e29e"),
            "W/\"2cf24dba5fb0a30e26e83b2ac5b9e29e\""
        );
    }

    #[test]
    fn a_flat_pair_without_a_value_is_nil_not_empty() {
        assert_eq!(
            parse_nested_query("foo").unwrap(),
            serde_json::json!({ "foo": null })
        );
        assert_eq!(
            parse_nested_query("foo=").unwrap(),
            serde_json::json!({ "foo": "" })
        );
        assert_eq!(
            parse_nested_query("foo=bar&foo=baz").unwrap(),
            serde_json::json!({ "foo": "baz" })
        );
    }

    #[test]
    fn brackets_build_arrays_and_hashes() {
        assert_eq!(
            parse_nested_query("a[]=1&a[]=2").unwrap(),
            serde_json::json!({ "a": ["1", "2"] })
        );
        assert_eq!(
            parse_nested_query("a[b]=1&a[c]=2").unwrap(),
            serde_json::json!({ "a": { "b": "1", "c": "2" } })
        );
        assert_eq!(
            parse_nested_query("a[b][c]=1").unwrap(),
            serde_json::json!({ "a": { "b": { "c": "1" } } })
        );
    }

    #[test]
    fn a_hash_inside_an_array_starts_a_new_element_on_a_repeated_key() {
        assert_eq!(
            parse_nested_query("a[][b]=1&a[][c]=2").unwrap(),
            serde_json::json!({ "a": [{ "b": "1", "c": "2" }] })
        );
        assert_eq!(
            parse_nested_query("a[][b]=1&a[][b]=2").unwrap(),
            serde_json::json!({ "a": [{ "b": "1" }, { "b": "2" }] })
        );
    }

    #[test]
    fn a_conflicting_shape_is_reported_rather_than_guessed() {
        assert_eq!(
            parse_nested_query("a=1&a[]=2"),
            Err(QueryError::ParameterType("a".to_owned()))
        );
        assert_eq!(
            parse_nested_query("a[]=1&a[b]=2"),
            Err(QueryError::ParameterType("a".to_owned()))
        );
    }

    #[test]
    fn an_empty_or_leading_bracket_key_is_dropped_the_way_rack_drops_it() {
        assert_eq!(parse_nested_query("=1").unwrap(), serde_json::json!({}));
        assert_eq!(
            parse_nested_query("[]=1").unwrap(),
            serde_json::json!({ "[]": "1" })
        );
        assert_eq!(
            parse_nested_query("a[=1").unwrap(),
            serde_json::json!({ "a[": "1" })
        );
    }

    #[test]
    fn a_separator_swallows_the_spaces_that_follow_it() {
        assert_eq!(
            parse_nested_query("a=1&  b=2").unwrap(),
            serde_json::json!({ "a": "1", "b": "2" })
        );
    }

    #[test]
    fn escapes_decode_before_nesting_is_read() {
        assert_eq!(
            parse_nested_query("a%5Bb%5D=x+y").unwrap(),
            serde_json::json!({ "a": { "b": "x y" } })
        );
    }

    #[test]
    fn only_two_hundred_and_two_hundred_one_are_tagged() {
        assert!(etag_status(StatusCode::OK));
        assert!(etag_status(StatusCode::CREATED));
        assert!(!etag_status(StatusCode::ACCEPTED));
        assert!(!etag_status(StatusCode::NOT_FOUND));
        assert!(!etag_status(StatusCode::UNPROCESSABLE_ENTITY));
    }
}

/// `Rack::Utils.select_best_encoding`: the best of `available` for the parsed `Accept-Encoding`
/// (only its first 16 entries count); `identity` is acceptable unless refused.
pub fn select_best_encoding<'a>(
    available: &[&'a str],
    accept_encoding: &[(String, f64)],
) -> Option<&'a str> {
    let accept_encoding = &accept_encoding[..accept_encoding.len().min(16)];
    let mut expanded: Vec<(String, f64, usize)> = Vec::new();
    let mut wildcard_seen = false;
    for (encoding, quality) in accept_encoding {
        let preference = available
            .iter()
            .position(|candidate| candidate == encoding)
            .unwrap_or(available.len());
        if encoding == "*" {
            if !wildcard_seen {
                for candidate in available {
                    if !accept_encoding.iter().any(|(named, _)| named == candidate) {
                        expanded.push(((*candidate).to_owned(), *quality, preference));
                    }
                }
                wildcard_seen = true;
            }
        } else {
            expanded.push((encoding.clone(), *quality, preference));
        }
    }
    let mut sorted = expanded.clone();
    sorted.sort_by(|(_, q1, p1), (_, q2, p2)| {
        q2.partial_cmp(q1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(p1.cmp(p2))
    });
    let mut candidates: Vec<String> = sorted.into_iter().map(|(encoding, ..)| encoding).collect();
    if !candidates.iter().any(|candidate| candidate == "identity") {
        candidates.push("identity".to_owned());
    }
    for (encoding, quality, _) in &expanded {
        if *quality == 0.0 {
            candidates.retain(|candidate| candidate != encoding);
        }
    }
    candidates
        .iter()
        .find_map(|candidate| available.iter().find(|name| *name == candidate).copied())
}

/// `Rack::Request#accept_encoding` (`parse_http_accept_header`).
pub fn parse_http_accept_header(header: &str) -> Vec<(String, f64)> {
    header
        .split(',')
        .filter_map(|part| {
            let part = crate::vendor::ruby_string::strip(part);
            if part.is_empty() {
                return None;
            }
            let (attribute, parameters) = match part.split_once(';') {
                Some((attribute, parameters)) => (attribute, Some(parameters)),
                None => (part, None),
            };
            let quality = parameters
                .map(crate::vendor::ruby_string::strip)
                .and_then(|parameters| parameters.strip_prefix("q="))
                .map(|value| {
                    value
                        .chars()
                        .take_while(|character| character.is_ascii_digit() || *character == '.')
                        .collect::<String>()
                })
                .filter(|digits| !digits.is_empty())
                .map(|digits| crate::vendor::ruby_coerce::to_f(&digits))
                .unwrap_or(1.0);
            Some((
                crate::vendor::ruby_string::strip(attribute).to_owned(),
                quality,
            ))
        })
        .collect()
}

/// `Rack::Deflater`, as `config.middleware.use Rack::Deflater` adds it: gzip only, for every
/// content type, flushing after each body part.
pub async fn deflater(request: Request, next: Next) -> Response {
    let accept_encoding = parse_http_accept_header(
        request
            .headers()
            .get(axum::http::header::ACCEPT_ENCODING)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default(),
    );
    let fullpath = fullpath(request.uri());
    let mut response = next.run(request).await;
    if !should_deflate(&response) {
        return response;
    }

    let encoding = select_best_encoding(&["gzip", "identity"], &accept_encoding);
    let vary = response
        .headers()
        .get_all(axum::http::header::VARY)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .collect::<Vec<_>>()
        .join(",");
    // `vary.to_s.split(",").map(&:strip)`: Ruby's split drops the trailing empty fields.
    let fields = crate::vendor::ruby_string::split(&vary, ',');
    let mut entries: Vec<String> = fields
        .into_iter()
        .map(|field| crate::vendor::ruby_string::strip(field).to_owned())
        .collect();
    if !entries
        .iter()
        .any(|entry| entry == "*" || entry.eq_ignore_ascii_case("accept-encoding"))
    {
        entries.push("Accept-Encoding".to_owned());
        if let Ok(value) = HeaderValue::from_str(&entries.join(",")) {
            response
                .headers_mut()
                .insert(axum::http::header::VARY, value);
        }
    }

    match encoding {
        Some("gzip") => {
            let mtime = match response.headers().get(axum::http::header::LAST_MODIFIED) {
                // `Time.httpdate` raises on a malformed date.
                Some(value) => match value
                    .to_str()
                    .ok()
                    .and_then(|value| httpdate::parse_http_date(value).ok())
                {
                    Some(time) => time
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|duration| duration.as_secs() as u32)
                        .unwrap_or(0),
                    None => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
                },
                None => 0,
            };
            response.headers_mut().insert(
                axum::http::header::CONTENT_ENCODING,
                HeaderValue::from_static("gzip"),
            );
            response.headers_mut().remove(CONTENT_LENGTH);
            let (parts, body) = response.into_parts();
            Response::from_parts(parts, gzip_stream(body, mtime))
        }
        Some(_) => response,
        None => {
            let message = format!(
                "An acceptable encoding for the requested resource {fullpath} could not be found."
            );
            let mut response = (StatusCode::NOT_ACCEPTABLE, message.clone()).into_response();
            response
                .headers_mut()
                .insert(CONTENT_TYPE, HeaderValue::from_static("text/plain"));
            response
                .headers_mut()
                .insert(CONTENT_LENGTH, HeaderValue::from(message.len()));
            response
        }
    }
}

/// `Rack::Deflater#should_deflate?`.
fn should_deflate(response: &Response) -> bool {
    let status = response.status().as_u16();
    if (100..200).contains(&status) || status == 204 || status == 304 {
        return false;
    }
    let header = |name| {
        response
            .headers()
            .get(name)
            .and_then(|value: &HeaderValue| value.to_str().ok())
    };
    if header(CACHE_CONTROL).is_some_and(|value| has_word(value, "no-transform")) {
        return false;
    }
    if header(axum::http::header::CONTENT_ENCODING)
        .is_some_and(|value| !has_word(value, "identity"))
    {
        return false;
    }
    header(CONTENT_LENGTH) != Some("0")
}

/// `/\bword\b/`.
fn has_word(value: &str, word: &str) -> bool {
    let is_word = |character: char| character.is_ascii_alphanumeric() || character == '_';
    value.match_indices(word).any(|(index, _)| {
        let before = value[..index].chars().next_back();
        let after = value[index + word.len()..].chars().next();
        !before.is_some_and(is_word) && !after.is_some_and(is_word)
    })
}

/// `Rack::Deflater::GzipStream`: a gzip member whose header carries `mtime` (the current time
/// when zero, as `Zlib::GzipWriter` writes it), sync-flushed after every non-empty part.
fn gzip_stream(body: Body, mtime: u32) -> Body {
    use futures_util::StreamExt as _;
    use std::io::Write as _;

    let mtime = if mtime == 0 {
        chrono::Utc::now().timestamp() as u32
    } else {
        mtime
    };
    let encoder = flate2::GzBuilder::new()
        .mtime(mtime)
        .operating_system(3)
        .write(Vec::new(), flate2::Compression::default());
    let stream = futures_util::stream::unfold(
        (body.into_data_stream(), Some(encoder)),
        |(mut parts, encoder)| async move {
            let mut encoder = encoder?;
            loop {
                match parts.next().await {
                    Some(Ok(part)) if part.is_empty() => continue,
                    Some(Ok(part)) => {
                        let written = encoder
                            .write_all(&part)
                            .and_then(|()| encoder.flush())
                            .map(|()| std::mem::take(encoder.get_mut()));
                        return Some((
                            written.map(axum::body::Bytes::from),
                            (parts, Some(encoder)),
                        ));
                    }
                    Some(Err(error)) => {
                        return Some((Err(std::io::Error::other(error)), (parts, None)));
                    }
                    None => {
                        let finished = encoder.finish().map(axum::body::Bytes::from);
                        return Some((finished, (parts, None)));
                    }
                }
            }
        },
    );
    Body::from_stream(stream)
}

#[cfg(test)]
mod deflater_tests {
    use super::*;

    #[test]
    fn select_best_encoding_follows_rack() {
        let available = ["gzip", "identity"];
        let parse = parse_http_accept_header;
        assert_eq!(
            select_best_encoding(&available, &parse("gzip, deflate")),
            Some("gzip")
        );
        assert_eq!(
            select_best_encoding(&available, &parse("")),
            Some("identity")
        );
        assert_eq!(
            select_best_encoding(&available, &parse("br;q=1.0, gzip;q=0.5")),
            Some("gzip")
        );
        assert_eq!(
            select_best_encoding(&available, &parse("identity;q=1, gzip;q=0.5")),
            Some("identity")
        );
        assert_eq!(select_best_encoding(&available, &parse("*")), Some("gzip"));
        assert_eq!(
            select_best_encoding(&available, &parse("gzip;q=0, identity;q=0")),
            None
        );
        // The wildcard expands to every available encoding, identity included, and q=0
        // removes them all.
        assert_eq!(select_best_encoding(&available, &parse("*;q=0")), None);
        assert_eq!(
            select_best_encoding(&available, &parse("identity;q=0")),
            None
        );
    }

    #[tokio::test]
    async fn gzip_stream_writes_one_member_with_the_mtime() {
        use std::io::Read as _;

        let parts = vec![
            Ok::<_, std::io::Error>(axum::body::Bytes::from("hello ")),
            Ok(axum::body::Bytes::new()),
            Ok(axum::body::Bytes::from("world")),
        ];
        let body = Body::from_stream(futures_util::stream::iter(parts));
        let bytes = to_bytes(gzip_stream(body, 1_700_000_000), usize::MAX)
            .await
            .unwrap();
        assert_eq!(bytes[4..8], 1_700_000_000_u32.to_le_bytes());
        assert_eq!(bytes[9], 3);
        let mut decoded = String::new();
        flate2::read::GzDecoder::new(&bytes[..])
            .read_to_string(&mut decoded)
            .unwrap();
        assert_eq!(decoded, "hello world");
    }

    #[test]
    fn should_deflate_skips_untransformable_responses() {
        let response = |status: u16, headers: &[(&'static str, &'static str)]| {
            let mut response = Response::new(Body::from("x"));
            *response.status_mut() = StatusCode::from_u16(status).unwrap();
            for (name, value) in headers {
                response
                    .headers_mut()
                    .insert(*name, HeaderValue::from_static(value));
            }
            response
        };
        assert!(should_deflate(&response(200, &[])));
        assert!(!should_deflate(&response(204, &[])));
        assert!(!should_deflate(&response(304, &[])));
        assert!(!should_deflate(&response(
            200,
            &[("cache-control", "private, no-transform")]
        )));
        assert!(should_deflate(&response(
            200,
            &[("cache-control", "no-transformer")]
        )));
        assert!(!should_deflate(&response(
            200,
            &[("content-encoding", "br")]
        )));
        assert!(should_deflate(&response(
            200,
            &[("content-encoding", "identity")]
        )));
        assert!(!should_deflate(&response(200, &[("content-length", "0")])));
    }
}

/// `Rack::Request#fullpath`: the path with its query string.
pub fn fullpath(uri: &axum::http::Uri) -> String {
    uri.path_and_query()
        .map(|value| value.as_str().to_owned())
        .unwrap_or_else(|| uri.path().to_owned())
}
