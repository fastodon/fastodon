use crate::vendor::ruby_string::is_blank;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use indexmap::IndexMap;

use crate::error::{AppError, AppResult};
use crate::models::fasp::provider::Provider;
use crate::support::action_dispatch::mime::{self, MimeType, Negotiation};
use crate::support::action_dispatch::request::RequestEnv;
use crate::vendor::linzer;
use crate::AppState;

pub const NO_OLDER_THAN: i64 = 5 * 60;

pub const SIGNED_COMPONENTS: [&str; 2] = ["@status", "content-digest"];

pub const CACHE_CONTROL_DEFAULTS: &str = "private, no-store";

pub fn base64_digest(body: &[u8]) -> String {
    let digest = openssl::hash::hash(openssl::hash::MessageDigest::sha256(), body)
        .expect("sha256 is available");
    crate::vendor::base64::strict_encode64(&digest)
}

pub fn content_digest(body: &[u8]) -> String {
    format!("sha-256=:{}:", base64_digest(body))
}

pub fn digest_from_header(value: &str) -> Option<&str> {
    let rest = value.split_once("sha-256=:")?.1;
    rest.split_once(':').map(|(digest, _)| digest)
}

pub fn include_content(status: u16) -> bool {
    !matches!(status, 100..=199 | 204 | 205 | 304)
}

pub fn negotiation(env: &RequestEnv) -> Negotiation<'_> {
    Negotiation {
        route_format: None,
        ..env.mime_negotiation()
    }
}

pub fn respond_to_json(env: &RequestEnv) -> Option<MimeType> {
    mime::respond_to(&negotiation(env), &[mime::json()])
}

pub struct Rendered {
    pub status: u16,
    pub body: Vec<u8>,
    pub content_type: Option<String>,
}

impl Rendered {
    pub fn head(status: u16, format: Option<&MimeType>) -> Self {
        Self {
            status,
            body: Vec::new(),
            content_type: include_content(status)
                .then(|| format.map(|format| format.string.clone()))
                .flatten(),
        }
    }

    pub fn json(status: u16, document: &serde_json::Value) -> Self {
        Self {
            status,
            body: crate::vendor::active_support_json::encode(document).into_bytes(),
            content_type: Some("application/json; charset=utf-8".to_owned()),
        }
    }

    pub fn into_response(self) -> Response {
        let code = StatusCode::from_u16(self.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        let mut response = (code, self.body).into_response();
        response.headers_mut().remove(CONTENT_TYPE);
        if let Some(value) = self
            .content_type
            .and_then(|value| HeaderValue::from_str(&value).ok())
        {
            response.headers_mut().insert(CONTENT_TYPE, value);
        }
        apply_cache_control(&mut response);
        response
    }
}

pub fn head(status: u16, format: Option<&MimeType>) -> Response {
    Rendered::head(status, format).into_response()
}

fn apply_cache_control(response: &mut Response) {
    response.headers_mut().insert(
        CACHE_CONTROL,
        HeaderValue::from_static(CACHE_CONTROL_DEFAULTS),
    );
}

pub fn error_page(code: u16) -> Rendered {
    Rendered {
        status: code,
        body: Vec::new(),
        content_type: Some("text/html; charset=utf-8".to_owned()),
    }
}

pub fn error_json(code: u16) -> Rendered {
    Rendered::json(
        code,
        &serde_json::json!({ "error": crate::vendor::rack::http_status_message(code) }),
    )
}

pub fn respond_with_error(env: &RequestEnv, code: u16) -> Response {
    match respond_to_json(env) {
        Some(_) => error_json(code).into_response(),
        None => error_page(code).into_response(),
    }
}

pub fn fasp_enabled(state: &AppState) -> bool {
    let features = crate::support::mastodon::feature::enabled_features(
        state.runtime.config.experimental_features.as_deref(),
    );
    crate::support::mastodon::feature::feature_enabled("fasp", &features)
}

pub fn before_action(
    state: &AppState,
    env: &RequestEnv,
) -> Result<(), crate::app::controllers::application_controller::Halted> {
    if state.runtime.self_destruct {
        return Err(respond_with_error(env, 410).into());
    }
    if !fasp_enabled(state) {
        return Err(respond_with_error(env, 404).into());
    }
    Ok(())
}

pub async fn authenticate(
    state: &AppState,
    env: &RequestEnv,
) -> Result<Provider, crate::app::controllers::application_controller::Halted> {
    before_action(state, env)?;

    let unauthorized = || match respond_to_json(env) {
        Some(format) => head(401, Some(&format)),
        None => respond_with_error(env, 406),
    };

    validate_content_digest(env).map_err(|()| unauthorized())?;
    match validate_signature(state, env).await {
        Ok(provider) => Ok(provider),
        Err(SignatureError::Authentication) => Err(unauthorized().into()),
        Err(SignatureError::Application(error)) => Err(error.into_response().into()),
    }
}

fn validate_content_digest(env: &RequestEnv) -> Result<(), ()> {
    let header = env
        .header("content-digest")
        .filter(|value| !is_blank(value));
    let received = header.and_then(digest_from_header).ok_or(())?;
    if received != base64_digest(&env.body) {
        return Err(());
    }
    Ok(())
}

enum SignatureError {
    Authentication,
    Application(AppError),
}

async fn validate_signature(
    state: &AppState,
    env: &RequestEnv,
) -> Result<Provider, SignatureError> {
    if env.header("signature-input").is_none_or(is_blank) {
        return Err(SignatureError::Authentication);
    }

    let rack = env.rack_request();
    let message = linzer::Message::new(&rack);
    let mut headers: IndexMap<String, Option<String>> = IndexMap::new();
    for (name, value) in env.action_dispatch_headers() {
        headers.insert(name, Some(value));
    }

    let signature =
        linzer::Signature::build(&headers, None).map_err(|_| SignatureError::Authentication)?;
    let key_id = match signature.parameters.get("keyid") {
        Some(crate::vendor::starry::Value::String(value)) => value.clone(),
        Some(crate::vendor::starry::Value::Token(value)) => value.clone(),
        _ => return Err(SignatureError::Authentication),
    };

    let provider =
        match Provider::find_confirmed(state.reading(), crate::vendor::ruby_coerce::to_i(&key_id))
            .await
        {
            Ok(provider) => provider,
            Err(AppError::NotFound) => return Err(SignatureError::Authentication),
            Err(error) => return Err(SignatureError::Application(error)),
        };

    linzer::verify(
        linzer::PublicKey::Ed25519(&provider.provider_public_key_pem),
        &message,
        &signature,
        chrono::Utc::now().timestamp(),
        Some(NO_OLDER_THAN),
    )
    .map_err(|_| SignatureError::Authentication)?;

    Ok(provider)
}

pub fn sign_response(provider: &Provider, rendered: Rendered) -> AppResult<Response> {
    let digest = content_digest(&rendered.body);
    let message = linzer::OutboundResponse::new(rendered.status).header("content-digest", &digest);
    let signature = linzer::sign_ed25519_source(
        &provider.server_private_key_pem,
        None,
        &message,
        &SIGNED_COMPONENTS,
        chrono::Utc::now().timestamp(),
        linzer::DEFAULT_LABEL,
    )
    .map_err(|error| AppError::Internal(error.0))?;

    let mut response = rendered.into_response();
    for (name, value) in [
        ("content-digest", digest),
        ("signature-input", signature.signature_input),
        ("signature", signature.signature),
    ] {
        if let Ok(value) = HeaderValue::from_str(&value) {
            response.headers_mut().insert(name, value);
        }
    }
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_digest_header_is_the_rfc9530_sha256_form() {
        assert_eq!(
            content_digest(b"hello"),
            "sha-256=:LPJNul+wow4m6DsqxbninhsWHlwfp0JecwQzYpOLmCQ=:"
        );
        assert_eq!(digest_from_header("sha-256=:abc=:"), Some("abc="));
        assert_eq!(digest_from_header("md5=:abc=:"), None);
        assert!(include_content(201));
        assert!(include_content(401));
        assert!(!include_content(204));
        assert!(!include_content(304));
    }
}
