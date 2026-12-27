use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::Router;

use crate::app::controllers::api::fasp::base_controller::{self, Rendered};
use crate::error::AppResult;
use crate::models::fasp::debug_callback::DebugCallback;
use crate::support::action_dispatch::request::RequestEnv;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/fasp/debug/v0/callback/responses", post(create))
}

pub async fn create(State(state): State<AppState>, env: RequestEnv) -> AppResult<Response> {
    let provider = match base_controller::authenticate(&state, &env).await {
        Ok(provider) => provider,
        Err(response) => return Ok(response.into_response()),
    };

    let Some(format) = base_controller::respond_to_json(&env) else {
        return Ok(base_controller::respond_with_error(&state, &env, 406));
    };

    DebugCallback::create(
        state.writing(),
        provider.id,
        &env.remote_ip(&state.env)?,
        &String::from_utf8_lossy(&env.body),
    )
    .await?;

    base_controller::sign_response(&provider, Rendered::head(201, Some(&format)))
}
