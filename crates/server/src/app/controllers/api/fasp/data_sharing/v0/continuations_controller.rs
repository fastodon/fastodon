use axum::extract::{Path, State};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::Router;

use crate::app::controllers::api::fasp::base_controller::{self, Rendered};
use crate::error::AppResult;
use crate::models::fasp::backfill_request::BackfillRequest;
use crate::support::action_dispatch::request::RequestEnv;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route(
        "/api/fasp/data_sharing/v0/backfill_requests/{backfill_request_id}/continuation",
        post(create),
    )
}

pub async fn create(
    State(state): State<AppState>,
    Path(backfill_request_id): Path<String>,
    env: RequestEnv,
) -> AppResult<Response> {
    let provider = match base_controller::authenticate(&state, &env).await {
        Ok(provider) => provider,
        Err(response) => return Ok(response.into_response()),
    };

    let Ok(request) = BackfillRequest::find_for_provider(
        state.reading(),
        provider.id,
        crate::vendor::ruby_coerce::to_i(&backfill_request_id),
    )
    .await
    else {
        return Ok(base_controller::respond_with_error(&state, &env, 404));
    };

    let mut redis = state.redis.clone();
    request.queue_fulfillment_job(&mut redis).await?;

    base_controller::sign_response(&provider, Rendered::head(204, None))
}
