use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::routing::put;
use axum::{Json, Router};
use serde_json::json;

use crate::app::controllers::api::web::base_controller;
use crate::error::AppResult;
use crate::models::web::setting::Setting;
use crate::support::action_dispatch::request::RequestEnv;
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/web/settings", put(update).patch(update))
}

pub async fn update(State(state): State<AppState>, env: RequestEnv) -> AppResult<Response> {
    let user_id = base_controller::require_web_user(&state, &env).await?;

    let params = Parameters::from_body(
        env.header("content-type").unwrap_or_default(),
        &env.body,
        &env.query_string,
    )?;
    let data = params
        .get("data")
        .cloned()
        .unwrap_or(serde_json::Value::Null);

    Setting::save_for_user(state.writing(), user_id, &data).await?;

    Ok(Json(json!({})).into_response())
}
