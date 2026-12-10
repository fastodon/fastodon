use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::Value;

use crate::app::controllers::api::v1::admin::metrics_params;
use crate::app::lib::admin::metrics::dimension;
use crate::auth::OptionalCurrentUser;
use crate::error::AppResult;
use crate::vendor::action_controller::Parameters;
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer, AppState};

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/admin/dimensions", post(create))
}

pub async fn create(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    request: axum::extract::Request,
) -> AppResult<Response> {
    metrics_params::authorize_scope(&user)?;
    let params = Parameters::from_request(request).await?;
    let window = metrics_params::datetime_window(&params)?;
    let limit = params
        .string("limit")
        .as_deref()
        .map(crate::vendor::ruby_coerce::to_i);
    let dimensions = dimension::retrieve(
        &metrics_params::keys(&params),
        window,
        limit,
        &metrics_params::metrics_params(&params),
    )
    .map_err(|error| crate::vendor::action_controller::parameter_missing(&error.0))?;

    metrics_params::authorize_dashboard(&state, &user).await?;

    let config = dimension::Config::resolve(&state.env, state.rails_env());
    let locale = crate::app::controllers::concerns::localized::current_locale(&state.env);
    let mut redis = state.redis.clone();
    let mut body = Vec::with_capacity(dimensions.len());
    for entry in &dimensions {
        let data = entry
            .load(state.reading(), &mut redis, &config, &locale)
            .await?;
        body.push(ap_serializer::render_rest(
            &rest_serializer::admin_dimension(entry.key.name(), data),
        ));
    }

    Ok(Json(Value::Array(body)).into_response())
}
