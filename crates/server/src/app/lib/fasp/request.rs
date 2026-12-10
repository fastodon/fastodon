use openssl::hash::{hash, MessageDigest};

use crate::vendor::base64;
use crate::vendor::linzer::{self, OutboundRequest};

pub const COVERED_COMPONENTS: [&str; 3] = ["@method", "@target-uri", "content-digest"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    UnexpectedResponse(u16),
    SignatureVerification(String),
    Signing(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnexpectedResponse(code) => write!(f, "{code}"),
            Self::SignatureVerification(message) | Self::Signing(message) => {
                write!(f, "{message}")
            }
        }
    }
}

impl std::error::Error for Error {}

pub fn content_digest(body: &[u8]) -> String {
    let digest = hash(MessageDigest::sha256(), body).expect("SHA-256 is available");
    format!("sha-256=:{}:", base64::strict_encode64(&digest))
}

pub fn request_headers(body: &[u8]) -> Vec<(String, String)> {
    vec![
        ("accept".to_owned(), "application/json".to_owned()),
        ("content-type".to_owned(), "application/json".to_owned()),
        ("content-digest".to_owned(), content_digest(body)),
    ]
}

pub fn url(base_url: &str, path: &str) -> String {
    let base = if path.starts_with('/') {
        base_url.trim_end_matches('/')
    } else {
        base_url
    };
    format!("{base}{path}")
}

pub fn signed_headers(
    server_private_key_pem: &str,
    remote_identifier: &str,
    verb: &str,
    url: &str,
    body: &[u8],
    created: i64,
) -> Result<Vec<(String, String)>, Error> {
    let mut headers = request_headers(body);
    let mut message = OutboundRequest::new(verb, url);
    for (name, value) in &headers {
        message = message.header(name, value);
    }

    let signature = linzer::sign_ed25519(
        server_private_key_pem,
        Some(remote_identifier),
        &message,
        &COVERED_COMPONENTS,
        created,
        linzer::DEFAULT_LABEL,
    )
    .map_err(|error| Error::Signing(error.0))?;

    headers.push(("signature-input".to_owned(), signature.signature_input));
    headers.push(("signature".to_owned(), signature.signature));
    Ok(headers)
}

/// `Fasp::Request#perform_request`: signs and sends the request, validates the response,
/// tracks the provider's delivery and returns the parsed body, `None` when it is empty.
#[allow(clippy::too_many_arguments)]
pub async fn perform(
    pool: &sqlx::PgPool,
    redis: &mut redis::aio::ConnectionManager,
    environment: &crate::app::lib::request::Environment,
    provider: &crate::models::fasp::provider::Provider,
    verb: &str,
    path: &str,
    body: Option<&serde_json::Value>,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<Option<serde_json::Value>, PerformError> {
    let host = provider.delivery_failure_host();
    let result = perform_request(
        pool,
        redis,
        environment,
        provider,
        &host,
        verb,
        path,
        body,
        now,
    )
    .await;
    // `rescue *::Mastodon::HTTP_CONNECTION_ERRORS`: track the failure and re-raise.
    if let Err(error) = &result {
        if error.is_connection_error() {
            crate::app::lib::delivery_failure_tracker::track_failure(
                pool,
                redis,
                &host,
                crate::app::lib::delivery_failure_tracker::Resolution::Minutes,
                now,
            )
            .await
            .map_err(|error| PerformError::Tracker(error.to_string()))?;
        }
    }
    result
}

#[allow(clippy::too_many_arguments)]
async fn perform_request(
    pool: &sqlx::PgPool,
    redis: &mut redis::aio::ConnectionManager,
    environment: &crate::app::lib::request::Environment,
    provider: &crate::models::fasp::provider::Provider,
    host: &str,
    verb: &str,
    path: &str,
    body: Option<&serde_json::Value>,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<Option<serde_json::Value>, PerformError> {
    let target = url(&provider.base_url, path);
    // `body.present? ? body.to_json : ''`
    let serialized = body
        .filter(|body| !crate::app::helpers::json_ld_helper::blank(body))
        .map_or_else(String::new, crate::vendor::active_support_json::encode);
    let headers = signed_headers(
        &provider.server_private_key_pem,
        &provider.remote_identifier,
        verb,
        &target,
        serialized.as_bytes(),
        now.timestamp(),
    )
    .map_err(PerformError::Fasp)?;

    let prepared = crate::app::lib::request::PreparedRequest::raw(
        verb,
        &target,
        &headers,
        Some(serialized.into_bytes()),
        environment,
    )
    .map_err(PerformError::Transport)?;

    let (code, response_headers, response_body) = crate::app::lib::request::detached(move || {
        let mut client = crate::app::lib::request::HttpClient::one_shot();
        let mut response = prepared.perform_once(&mut client)?;
        let code = response.code;
        let headers = response.headers.clone();
        let body = response.truncated_body(crate::app::lib::request::DEFAULT_BODY_LIMIT)?;
        Ok((code, headers, body))
    })
    .await
    .map_err(PerformError::Transport)?;

    validate(
        &provider.provider_public_key_pem,
        code,
        &response_headers,
        &response_body,
        now.timestamp(),
    )
    .map_err(PerformError::Fasp)?;
    crate::app::lib::delivery_failure_tracker::track_success(pool, redis, host)
        .await
        .map_err(|error| PerformError::Tracker(error.to_string()))?;

    // `response.parse if response.body.present?`
    if response_body.is_empty() {
        return Ok(None);
    }
    parse(&response_headers, &response_body).map(Some)
}

/// `HTTP::Response#parse`: the body decoded by the adapter for the response's MIME type, of
/// which only JSON is registered.
fn parse(
    response_headers: &[(String, String)],
    body: &[u8],
) -> Result<serde_json::Value, PerformError> {
    let values: Vec<&str> = response_headers
        .iter()
        .filter(|(name, _)| name.eq_ignore_ascii_case("content-type"))
        .map(|(_, value)| value.as_str())
        .collect();
    // `HTTP::ContentType.mime_type`: `str.to_s[%r{^([^/]+/[^;]+)(?:$|;)}, 1]&.strip&.downcase`;
    // several values make an Array whose `to_s` never names a registered type.
    let mime_type = match values.as_slice() {
        [value] => mime_type(value),
        _ => None,
    };
    if mime_type.as_deref() != Some("application/json") {
        return Err(PerformError::UnknownMimeType(mime_type.unwrap_or_default()));
    }
    serde_json::from_slice(body).map_err(|error| PerformError::Parse(error.to_string()))
}

fn mime_type(value: &str) -> Option<String> {
    // `[^/]+` runs to the first slash, `[^;]+` from there to the first semicolon.
    let slash = value.find('/').filter(|&slash| slash > 0)?;
    let subtype = value[slash + 1..].split(';').next().unwrap_or_default();
    if subtype.is_empty() {
        return None;
    }
    Some(value[..slash + 1 + subtype.len()].trim().to_lowercase())
}

#[derive(Debug)]
pub enum PerformError {
    Fasp(Error),
    Transport(crate::app::lib::request::Error),
    /// `HTTP::Error, "Unknown MIME type: ..."` from `response.parse`.
    UnknownMimeType(String),
    /// `JSON::ParserError`.
    Parse(String),
    /// Recording the delivery in `DeliveryFailureTracker` failed.
    Tracker(String),
}

impl std::fmt::Display for PerformError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Fasp(error) => write!(f, "{error}"),
            Self::Transport(error) => write!(f, "{error:?}"),
            Self::UnknownMimeType(mime_type) => write!(f, "Unknown MIME type: {mime_type}"),
            Self::Parse(message) | Self::Tracker(message) => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for PerformError {}

impl PerformError {
    /// One of `Mastodon::HTTP_CONNECTION_ERRORS`, the `HTTP::Error` family among them.
    pub fn is_connection_error(&self) -> bool {
        match self {
            Self::Transport(error) => error.is_http_error(),
            Self::UnknownMimeType(_) => true,
            _ => false,
        }
    }
}

pub fn validate(
    provider_public_key_pem: &str,
    code: u16,
    response_headers: &[(String, String)],
    body: &[u8],
    now: i64,
) -> Result<(), Error> {
    if code >= 400 {
        return Err(Error::UnexpectedResponse(code));
    }

    let header = |name: &str| {
        response_headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    };

    let digest = header("content-digest").filter(|value| !value.trim().is_empty());
    let Some(digest) = digest else {
        return Err(Error::SignatureVerification(
            "content-digest missing".to_owned(),
        ));
    };
    if digest != content_digest(body) {
        return Err(Error::SignatureVerification(
            "content-digest does not match".to_owned(),
        ));
    }
    if header("signature-input").is_none_or(|value| value.trim().is_empty()) {
        return Err(Error::SignatureVerification(
            "signature-input is missing".to_owned(),
        ));
    }

    verify_response(provider_public_key_pem, response_headers, code, now)
}

fn verify_response(
    provider_public_key_pem: &str,
    response_headers: &[(String, String)],
    code: u16,
    now: i64,
) -> Result<(), Error> {
    let mut headers = indexmap::IndexMap::new();
    for (name, value) in response_headers {
        headers.insert(name.to_ascii_lowercase(), Some(value.clone()));
    }

    let signature = linzer::Signature::build(&headers, None)
        .map_err(|error| Error::SignatureVerification(error.0))?;

    let mut source = ResponseSource {
        status: code,
        headers: response_headers
            .iter()
            .map(|(name, value)| (name.to_ascii_lowercase(), value.clone()))
            .collect(),
    };
    source.headers.sort_by(|a, b| a.0.cmp(&b.0));

    linzer::verify(
        linzer::PublicKey::Ed25519(provider_public_key_pem),
        &source,
        &signature,
        now,
        None,
    )
    .map_err(|error| Error::SignatureVerification(error.0))
}

pub struct ResponseSource {
    pub status: u16,
    pub headers: Vec<(String, String)>,
}

impl linzer::SignatureSource for ResponseSource {
    fn value_for(&self, field_id: &linzer::FieldId) -> Option<String> {
        let item = field_id.item.clone()?;
        if !item.parameters.is_empty() {
            return None;
        }
        let crate::vendor::starry::Value::String(name) = &item.value else {
            return None;
        };
        if field_id.derived() {
            return (name == "@status").then(|| self.status.to_string());
        }
        self.headers
            .iter()
            .find(|(key, _)| key == &name.to_ascii_lowercase())
            .map(|(_, value)| crate::vendor::ruby_string::strip(value).to_owned())
    }

    fn has_field(&self, component: &str) -> Result<bool, linzer::LinzerError> {
        let field_id = linzer::FieldId::new(component);
        if field_id.item.is_none() {
            return Ok(false);
        }
        Ok(linzer::SignatureSource::value_for(self, &field_id).is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mime_type_matches_http_content_type() {
        // Outputs of `HTTP::ContentType.parse(value).mime_type`.
        for (value, expected) in [
            ("application/json", Some("application/json")),
            (
                " Application/JSON ; charset=utf-8",
                Some("application/json"),
            ),
            ("a;b/c", Some("a;b/c")),
            ("a/;x", None),
            ("/json", None),
            (
                "application/activity+json",
                Some("application/activity+json"),
            ),
            ("", None),
            ("text/html;", Some("text/html")),
        ] {
            assert_eq!(mime_type(value).as_deref(), expected, "{value:?}");
        }
    }

    #[test]
    fn only_a_single_json_content_type_is_parsed() {
        let header = |value: &str| ("Content-Type".to_owned(), value.to_owned());
        assert_eq!(
            parse(&[header("application/json; charset=utf-8")], b"[\"a\"]").unwrap(),
            serde_json::json!(["a"])
        );
        for headers in [
            vec![],
            vec![header("application/activity+json")],
            vec![header("application/json"), header("application/json")],
        ] {
            let error = parse(&headers, b"[]").unwrap_err();
            assert!(matches!(error, PerformError::UnknownMimeType(_)), "{error}");
            assert!(error.is_connection_error());
        }
        assert!(matches!(
            parse(&[header("application/json")], b"{"),
            Err(PerformError::Parse(_))
        ));
    }
}
