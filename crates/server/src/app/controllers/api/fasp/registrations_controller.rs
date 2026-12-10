use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::Router;
use serde_json::json;

use crate::app::controllers::api::fasp::base_controller::{self, Rendered};
use crate::error::AppResult;
use crate::models::fasp::provider::{NewProvider, Provider};
use crate::support::action_dispatch::request::RequestEnv;
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/fasp/registration", post(create))
}

pub async fn create(State(state): State<AppState>, env: RequestEnv) -> AppResult<Response> {
    if let Err(response) = base_controller::before_action(&state, &env) {
        return Ok(response.into_response());
    }

    let params = Parameters::from_body(
        env.header("content-type").unwrap_or_default(),
        &env.body,
        &env.query_string,
    )?;

    let provider = Provider::create(
        state.writing(),
        &NewProvider {
            name: params.string("name"),
            base_url: params.string("baseUrl"),
            remote_identifier: params.string("serverId"),
            provider_public_key_base64: params.string("publicKey"),
        },
    )
    .await?;

    let document = json!({
        "faspId": provider.id.to_string(),
        "publicKey": provider.server_public_key_base64(),
        "registrationCompletionUri": state
            .runtime
            .renderer
            .ctx
            .routes
            .new_admin_fasp_provider_registration_url(provider.id),
    });

    base_controller::sign_response(&provider, Rendered::json(200, &document))
}
