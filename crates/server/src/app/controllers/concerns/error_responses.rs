use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};

use crate::app::views::errors;
use crate::error::AppError;
use crate::vendor::rack::http_status_message;

pub const BAD_REQUEST: u16 = 400;
pub const FORBIDDEN: u16 = 403;
pub const NOT_FOUND: u16 = 404;
pub const NOT_ACCEPTABLE: u16 = 406;
pub const GONE: u16 = 410;
pub const UNPROCESSABLE_CONTENT: u16 = 422;
pub const TOO_MANY_REQUESTS: u16 = 429;
pub const INTERNAL_SERVER_ERROR: u16 = 500;
pub const SERVICE_UNAVAILABLE: u16 = 503;

pub fn status_for(error: &AppError) -> u16 {
    match error {
        AppError::InvalidAuthenticityToken => UNPROCESSABLE_CONTENT,
        AppError::InvalidParameter(_) => BAD_REQUEST,
        AppError::NotFound | AppError::NotFoundWithMessage(_) => NOT_FOUND,
        AppError::Db(sqlx::Error::RowNotFound) => NOT_FOUND,
        AppError::NotAcceptable => NOT_ACCEPTABLE,
        AppError::NotPermitted | AppError::Forbidden(_) => FORBIDDEN,
        AppError::TemporaryProblem | AppError::ServiceUnavailable(_) => SERVICE_UNAVAILABLE,
        AppError::RateLimitExceeded => TOO_MANY_REQUESTS,
        AppError::Status(code) => *code,
        _ => INTERNAL_SERVER_ERROR,
    }
}

pub fn wants_json_error() -> bool {
    use crate::support::action_dispatch::mime;

    let target = crate::app::controllers::concerns::request_target::current();
    let chosen = mime::respond_to(&target.negotiation(), &[mime::all(), mime::json()]);
    chosen.is_some_and(|format| format.equivalent(&mime::json()))
}

pub fn respond_with_error(
    state: &crate::AppState,
    user_locale: Option<&str>,
    error: &AppError,
) -> Response {
    use crate::app::controllers::concerns::localized;

    let code = status_for(error);
    // Rails logs every exception it rescues into a 500; without this a page's 500 leaves no trace.
    if code >= 500 {
        tracing::error!(error = ?error, "internal application error");
    }
    if wants_json_error() {
        return respond_with_error_json(code);
    }
    localized::set_current_user_locale(user_locale);
    let locale = localized::current_locale(&state.env);
    respond_with_error_html(state, &locale, code)
}

pub fn respond_with_error_json(code: u16) -> Response {
    let status = StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    (
        status,
        axum::Json(serde_json::json!({ "error": http_status_message(code) })),
    )
        .into_response()
}

pub fn respond_with_error_html(state: &crate::AppState, locale: &str, code: u16) -> Response {
    let status = StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let mut headers = HeaderMap::new();
    headers.insert(
        axum::http::header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    if let Ok(value) = HeaderValue::from_str(&content_security_policy(state)) {
        headers.insert(crate::config::content_security_policy::HEADER, value);
    }
    (status, headers, errors::render(state, locale, code)).into_response()
}

fn content_security_policy(state: &crate::AppState) -> String {
    use crate::app::lib::content_security_policy::Config as CspConfig;
    use crate::config::content_security_policy as csp;

    let rails_env = state.rails_env();
    let hosts = state.hosts();
    let config = CspConfig::from_env(&state.env, &hosts, rails_env);
    csp::global(
        &config,
        state.web.discovered_sso_host.as_deref(),
        &hosts.streaming_api_base_url,
    )
    .build(Some(&csp::nonce()), &csp::NONCE_DIRECTIVES)
}
