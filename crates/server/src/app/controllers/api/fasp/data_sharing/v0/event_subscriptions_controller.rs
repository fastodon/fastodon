use axum::extract::{Path, State};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, post};
use axum::Router;
use serde_json::json;

use crate::app::controllers::api::fasp::base_controller::{self, Rendered};
use crate::error::AppResult;
use crate::models::fasp::subscription::{Subscription, Threshold};
use crate::support::action_dispatch::request::RequestEnv;
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/fasp/data_sharing/v0/event_subscriptions",
            post(create),
        )
        .route(
            "/api/fasp/data_sharing/v0/event_subscriptions/{id}",
            delete(destroy),
        )
}

pub async fn create(State(state): State<AppState>, env: RequestEnv) -> AppResult<Response> {
    let provider = match base_controller::authenticate(&state, &env).await {
        Ok(provider) => provider,
        Err(response) => return Ok(response.into_response()),
    };

    let params = Parameters::from_body(
        env.header("content-type").unwrap_or_default(),
        &env.body,
        &env.query_string,
    )?;

    let subscription = Subscription::create(
        state.writing(),
        provider.id,
        params.string("category").as_deref().unwrap_or_default(),
        params
            .string("subscriptionType")
            .as_deref()
            .unwrap_or_default(),
        params
            .string("maxBatchSize")
            .as_deref()
            .and_then(super::backfill_requests_controller::integer_cast),
        params.get("threshold").map(Threshold::from_json),
    )
    .await
    .map_err(|error| crate::error::AppError::Internal(error.to_string()))?;

    base_controller::sign_response(
        &provider,
        Rendered::json(201, &json!({ "subscription": { "id": subscription.id } })),
    )
}

pub async fn destroy(
    State(state): State<AppState>,
    Path(id): Path<String>,
    env: RequestEnv,
) -> AppResult<Response> {
    let provider = match base_controller::authenticate(&state, &env).await {
        Ok(provider) => provider,
        Err(response) => return Ok(response.into_response()),
    };

    let Ok(subscription) = Subscription::find_for_provider(
        state.reading(),
        provider.id,
        crate::vendor::ruby_coerce::to_i(&id),
    )
    .await
    else {
        return Ok(base_controller::respond_with_error(&state, &env, 404));
    };

    subscription.destroy(state.writing()).await?;

    base_controller::sign_response(&provider, Rendered::head(204, None))
}
