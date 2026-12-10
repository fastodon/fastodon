use axum::extract::State;
use axum::http::header::LOCATION;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;

use crate::error::{AppError, AppResult};
use crate::support::action_dispatch::request::HeadersEnv;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/streaming", get(index))
        .route("/api/v1/streaming/{*any}", get(index))
}

pub async fn index(
    State(state): State<AppState>,
    HeadersEnv(env): HeadersEnv,
) -> AppResult<Response> {
    let base = state.hosts().streaming_api_base_url;
    let base = crate::vendor::addressable_uri::Uri::parse_str(&base)?;

    let host = env.rack_env.get("SERVER_NAME").cloned().unwrap_or_default();
    let port = env
        .rack_env
        .get("SERVER_PORT")
        .map(|value| crate::vendor::ruby_coerce::to_i(value))
        .unwrap_or_default();

    if base.host() == Some(host.as_str()) && port == base.port_number().map_or(80, i64::from) {
        return Err(AppError::NotFound);
    }

    let location = redirect_url(&env, &base)?;
    Ok((
        StatusCode::MOVED_PERMANENTLY,
        [(
            LOCATION,
            axum::http::HeaderValue::from_str(&location)
                .map_err(|error| AppError::Internal(error.to_string()))?,
        )],
    )
        .into_response())
}

fn redirect_url(
    env: &crate::support::action_dispatch::request::RequestEnv,
    base: &crate::vendor::addressable_uri::Uri,
) -> AppResult<String> {
    let scheme = env
        .rack_env
        .get("rack.url_scheme")
        .cloned()
        .unwrap_or_else(|| "http".to_owned());
    let mut url = format!("{scheme}://{}", base.host().unwrap_or_default());
    if let Some(port) = base.port_number() {
        url.push_str(&format!(":{port}"));
    }
    url.push_str(&env.original_fullpath());
    Ok(url)
}
