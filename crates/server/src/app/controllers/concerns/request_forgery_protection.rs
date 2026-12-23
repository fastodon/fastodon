use axum::body::{Body, Bytes};
use axum::extract::{Request, State};
use axum::http::{header, HeaderMap, Method};
use axum::middleware::Next;
use axum::response::Response;

use crate::app::controllers::concerns::error_responses;
use crate::vendor::request_forgery_protection as csrf;
use crate::AppState;

pub const HEADER: &str = "x-csrf-token";

pub fn safe_method(method: &Method) -> bool {
    matches!(
        *method,
        Method::GET | Method::HEAD | Method::OPTIONS | Method::TRACE
    )
}

fn real_token(state: &AppState, headers: &HeaderMap) -> Option<Vec<u8>> {
    let secret = crate::config::env::presence(&state.env, "SECRET_KEY_BASE")?;
    let cookie = headers
        .get(header::COOKIE)
        .and_then(|value| value.to_str().ok());
    let session =
        crate::support::action_dispatch::session::Session::load(cookie, secret, chrono::Utc::now());
    session
        .get_str(csrf::SESSION_KEY)
        .and_then(csrf::decode_csrf_token)
}

fn valid_origin(state: &AppState, headers: &HeaderMap) -> bool {
    let Some(origin) = headers
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok())
    else {
        return true;
    };
    let hosts = state.hosts();
    origin == crate::config::Routes::from_hosts(&hosts).base()
}

/// `verified_request?` for an API request that signs in with the session cookie rather than a
/// token. `Api::BaseController` protects with `:null_session`, so an unverified request is not
/// refused: it just has no session. A safe method needs nothing; another needs the same origin and
/// a valid `X-CSRF-Token`, which is how the web frontend's `api()` sends it. As in the HTML
/// middleware, the test environment does not check (`allow_forgery_protection = false`).
pub fn session_request_verified(
    state: &AppState,
    headers: &HeaderMap,
    method: &Method,
    path: &str,
) -> bool {
    if safe_method(method) || state.rails_env().is_test() {
        return true;
    }
    let real = real_token(state, headers).unwrap_or_default();
    valid_origin(state, headers)
        && headers
            .get(HEADER)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|token| {
                csrf::valid_authenticity_token(&real, token, path, method.as_str())
            })
}

fn form_token(content_type: &str, body: &Bytes, query: &str) -> Option<String> {
    crate::vendor::action_controller::Parameters::from_body(content_type, body, query)
        .ok()
        .and_then(|params| params.string(csrf::PARAMETER_NAME))
}

pub async fn verify(State(state): State<AppState>, request: Request, next: Next) -> Response {
    if safe_method(request.method()) {
        return next.run(request).await;
    }

    if matches!(
        request.uri().path(),
        "/oauth/token" | "/oauth/revoke" | "/oauth/introspect"
    ) || request.uri().path().starts_with("/auth/auth/")
        && request.uri().path().ends_with("/callback")
    {
        return next.run(request).await;
    }

    if state.rails_env().is_test() {
        return next.run(request).await;
    }

    let path = request.uri().path().to_owned();
    let method = request.method().as_str().to_owned();
    let query = request.uri().query().unwrap_or_default().to_owned();
    let content_type = request
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_owned();

    let real = real_token(&state, request.headers()).unwrap_or_default();
    // `forgery_protection_origin_check`, which `load_defaults` turns on in every environment.
    let origin_ok = valid_origin(&state, request.headers());

    let header_token = request
        .headers()
        .get(HEADER)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);

    let mut verified = origin_ok
        && header_token
            .as_deref()
            .is_some_and(|token| csrf::valid_authenticity_token(&real, token, &path, &method));

    let request = if verified {
        request
    } else {
        // A form with a file field posts multipart: its token is one of the parts.
        let (request, token) = if crate::vendor::rack::is_multipart(
            crate::vendor::rack::media_type(request.headers()).as_deref(),
        ) {
            let mut request = request;
            let token = crate::vendor::rack::multipart_form(&mut request)
                .await
                .as_ref()
                .as_ref()
                .ok()
                .and_then(|form| form.field(csrf::PARAMETER_NAME))
                .map(str::to_owned);
            (
                request,
                token.or_else(|| form_token("", &Bytes::new(), &query)),
            )
        } else {
            let (parts, body) = request.into_parts();
            let bytes =
                match axum::body::to_bytes(body, crate::vendor::rack::MAX_BUFFERED_BODY).await {
                    Ok(bytes) => bytes,
                    Err(_) => Bytes::new(),
                };
            let token = form_token(&content_type, &bytes, &query);
            (Request::from_parts(parts, Body::from(bytes)), token)
        };
        verified = origin_ok
            && token
                .is_some_and(|token| csrf::valid_authenticity_token(&real, &token, &path, &method));
        request
    };

    if !verified {
        let locale = crate::app::controllers::concerns::localized::current_locale(&state.env);
        return error_responses::respond_with_error_html(
            &state,
            &locale,
            error_responses::UNPROCESSABLE_CONTENT,
        );
    }

    next.run(request).await
}
