use axum::extract::State;
use axum::http::header::CONTENT_TYPE;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use serde_json::Value;

use crate::app::controllers::api::v1::instances::base_controller;
use crate::app::controllers::concerns::api::caching_concern;
use crate::app::controllers::concerns::cache_concern;
use crate::error::AppResult;
use crate::AppState;

pub const CACHE_KEY: &str = "api/v1/instances/peers/index";
pub const EXPIRES_IN: i64 = 24 * 60 * 60;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/instance/peers", get(index))
}

pub async fn index(State(state): State<AppState>) -> AppResult<Response> {
    let mut redis = state.redis.clone();
    let enabled = state
        .runtime
        .settings
        .read_bool(state.reading(), &mut redis, "peers_api_enabled")
        .await?;
    if !enabled || state.runtime.config.limited_federation_mode {
        // `head 404`: no body.
        return Ok(axum::http::StatusCode::NOT_FOUND.into_response());
    }

    let pool = state.reading().clone();
    let body = cache_concern::render_with_cache(&mut redis, CACHE_KEY, EXPIRES_IN, || async move {
        let domains: Vec<Value> = crate::models::instance::Instance::searchable(&pool)
            .await?
            .into_iter()
            .map(|instance| Value::String(instance.domain))
            .collect();
        Ok(Value::Array(domains).to_string())
    })
    .await?;

    let mut response = (
        [(
            CONTENT_TYPE,
            crate::support::action_dispatch::mime::JSON_UTF8,
        )],
        body,
    )
        .into_response();
    base_controller::vary_by_nothing(&mut response);
    caching_concern::cache_even_if_authenticated(&mut response);
    Ok(response)
}
