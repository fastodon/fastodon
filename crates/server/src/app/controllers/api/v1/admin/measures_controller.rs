use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::Value;

use crate::app::controllers::api::v1::admin::metrics_params;
use crate::app::lib::admin::metrics::measure;
use crate::auth::OptionalCurrentUser;
use crate::error::AppResult;
use crate::vendor::action_controller::Parameters;
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer, AppState};

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/admin/measures", post(create))
}

pub async fn create(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    request: axum::extract::Request,
) -> AppResult<Response> {
    metrics_params::authorize_scope(&user)?;
    let params = Parameters::from_request(request).await?;
    params.require("keys")?;
    let window = metrics_params::optional_datetime_window(&params)?;
    let measures = measure::retrieve(
        &metrics_params::keys(&params),
        window,
        &metrics_params::metrics_params(&params),
    )
    .map_err(|error| crate::vendor::action_controller::parameter_missing(&error.0))?;

    metrics_params::authorize_dashboard(&state, &user).await?;

    let mut redis = state.redis.clone();
    let mut body = Vec::with_capacity(measures.len());
    for entry in &measures {
        let loaded = entry.load(state.reading(), &mut redis).await?;
        body.push(ap_serializer::render_rest(&rest_serializer::admin_measure(
            &rest_serializer::AdminMeasure {
                key: entry.key.name().to_owned(),
                unit: entry.key.unit().map(str::to_owned),
                total: loaded.total.to_string(),
                human_value: entry
                    .key
                    .has_human_value()
                    .then(|| human_value(&state, loaded.total))
                    .flatten(),
                previous_total: loaded.previous_total.map(|previous| previous.to_string()),
                data: loaded.data,
            },
        )));
    }

    Ok(Json(Value::Array(body)).into_response())
}

fn human_value(state: &AppState, total: i64) -> Option<String> {
    crate::vendor::number_helper::number_to_human_size_for_locale(
        total,
        &crate::app::controllers::concerns::localized::current_locale(&state.env),
    )
}
