use axum::extract::{Request, State};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};

use crate::auth::CurrentUser;
use crate::error::AppResult;
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/reports", post(create))
}

pub async fn create(
    State(state): State<AppState>,
    user: CurrentUser,
    request: Request,
) -> Response {
    let account_id = user.account_id;
    let result = create_inner(State(state.clone()), user, request).await;
    crate::app::controllers::concerns::api::rate_limit_headers::with_rate_limit_headers(
        &state,
        account_id,
        crate::app::lib::rate_limiter::Family::Reports,
        result,
    )
    .await
}

async fn create_inner(
    State(state): State<AppState>,
    user: CurrentUser,
    request: Request,
) -> AppResult<Response> {
    user.require_scope(&["write", "write:reports"])?;

    let source = crate::models::account::find(state.writing(), user.account_id).await?;
    let params = Parameters::from_request(request).await?;
    let target_account_id = params
        .string("account_id")
        .map(|value| crate::vendor::ruby_coerce::to_i(&value))
        .unwrap_or_default();

    let target = crate::models::account::find(state.writing(), target_account_id).await?;

    let options = crate::app::services::report_service::Options {
        status_ids: ids(&params, "status_ids"),
        collection_ids: ids(&params, "collection_ids"),
        comment: params.string("comment").unwrap_or_default(),
        category: params.string("category"),
        rule_ids: Some(ids(&params, "rule_ids")),
        application_id: user.application_id,
        uri: None,
        forward: params.string("forward"),
        // Permitted as an array only; absent, the report goes to the account's own server.
        forward_to_domains: matches!(
            params.get("forward_to_domains"),
            Some(serde_json::Value::Array(_))
        )
        .then(|| params.array("forward_to_domains")),
    };

    let mut redis = state.redis.clone();
    let record = crate::app::services::report_service::call(
        state.writing(),
        &mut redis,
        &state.runtime.renderer.ctx,
        &source,
        &target,
        &options,
    )
    .await?;

    let document = crate::app::serializers::rest_hydrate::report(
        state.reading(),
        &mut redis,
        &state.runtime.renderer,
        &record,
    )
    .await?;

    Ok(Json(crate::app::serializers::ap_serializer::render_rest(
        &document,
    ))
    .into_response())
}

fn ids(params: &Parameters, key: &str) -> Vec<i64> {
    params
        .array(key)
        .iter()
        .map(|value| crate::vendor::ruby_coerce::to_i(value))
        .collect()
}
