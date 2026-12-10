use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use serde_json::Value;

use crate::app::controllers::api::v1::apps_controller;
use crate::auth::AccessToken;
use crate::error::{AppError, AppResult};
use crate::vendor::doorkeeper::application::Application;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/apps/verify_credentials", get(show))
}

pub async fn show(State(state): State<AppState>, user: AccessToken) -> AppResult<Json<Value>> {
    let application_id = user
        .application_id
        .ok_or_else(|| AppError::Unauthorized("The access token is invalid".to_owned()))?;
    let application = Application::find(state.reading(), application_id).await?;
    Ok(Json(apps_controller::serialize(&application)))
}
