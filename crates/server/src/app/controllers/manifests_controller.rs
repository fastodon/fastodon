use axum::extract::State;
use axum::http::header::CONTENT_TYPE;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;

use crate::error::{AppError, AppResult};
use crate::vendor::action_controller;
use crate::AppState;

pub const CONTENT_TYPE_VALUE: &str = "application/json; charset=utf-8";

pub const EXPIRES_IN: i64 = 3 * 60;

pub fn routes() -> Router<AppState> {
    Router::new().route("/manifest", get(show))
}

async fn show(State(state): State<AppState>) -> AppResult<Response> {
    let mut redis = state.redis.clone();
    let settings = &state.runtime.settings;

    let title =
        crate::app::presenters::instance_presenter::title(state.reading(), &mut redis, settings)
            .await?;
    let app_icon =
        crate::app::presenters::instance_presenter::app_icon(state.reading(), &mut redis).await?;

    let document = crate::app::serializers::manifest_serializer::serialize(
        &title,
        app_icon.as_ref(),
        &state.runtime.renderer,
        &state.vite.config,
        &state.vite.manifest,
    )
    .map_err(|error| AppError::Internal(format!("{error:?}")))?;

    let mut response = (
        [(CONTENT_TYPE, CONTENT_TYPE_VALUE)],
        crate::vendor::active_support_json::encode(&document),
    )
        .into_response();
    action_controller::expires_in(&mut response, EXPIRES_IN, true);
    Ok(response)
}
