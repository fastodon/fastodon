use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::Value;

use crate::app::controllers::api::v1::admin::metrics_params;
use crate::app::lib::admin::metrics::retention::Retention;
use crate::auth::OptionalCurrentUser;
use crate::error::AppResult;
use crate::vendor::action_controller::Parameters;
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer, AppState};

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/admin/retention", post(create))
}

pub async fn create(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    request: axum::extract::Request,
) -> AppResult<Response> {
    metrics_params::authorize_scope(&user)?;
    let params = Parameters::from_request(request).await?;
    let (start_at, end_at) = metrics_params::date_bounds(&params)?;
    let retention = Retention::new(start_at, end_at, params.string("frequency").as_deref());

    metrics_params::authorize_dashboard(&state, &user).await?;

    let mut redis = state.redis.clone();
    let cohorts = retention.cohorts(state.reading(), &mut redis).await?;

    let body: Vec<Value> = cohorts
        .iter()
        .map(|cohort| {
            ap_serializer::render_rest(&rest_serializer::admin_cohort(
                &rest_serializer::AdminCohort {
                    period: cohort.period,
                    frequency: cohort.frequency.clone(),
                    data: cohort
                        .data
                        .iter()
                        .map(|datum| rest_serializer::AdminCohortDatum {
                            date: datum.date,
                            rate: serde_json::json!(datum.rate),
                            value: Value::String(datum.value.clone()),
                        })
                        .collect(),
                },
            ))
        })
        .collect();

    Ok(Json(Value::Array(body)).into_response())
}
