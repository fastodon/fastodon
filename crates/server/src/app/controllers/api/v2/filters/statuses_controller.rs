use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Map, Value};

use crate::auth::CurrentUser;
use crate::error::AppResult;
use crate::models::custom_filter::FilterRecord;
use crate::models::custom_filter_status::CustomFilterStatus;
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer, AppState};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/v2/filters/{filter_id}/statuses",
            get(index).post(create),
        )
        .route("/api/v2/filters/statuses/{id}", get(show).delete(destroy))
}

#[derive(Debug, Default, Deserialize)]
pub struct StatusParams {
    pub status_id: Option<Value>,
}

pub fn serialize(id: i64, status_id: i64) -> Value {
    ap_serializer::render_rest(&rest_serializer::filter_status(
        &rest_serializer::FilterStatus { id, status_id },
    ))
}

pub async fn index(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(filter_id): Path<String>,
) -> AppResult<Json<Value>> {
    user.require_scope(&["read", "read:filters"])?;
    let filter_id = crate::app::controllers::api::base_controller::parse_id(&filter_id)?;

    let filter =
        FilterRecord::find_for_account(state.reading(), user.account_id, filter_id).await?;
    Ok(Json(Value::Array(
        filter
            .statuses
            .iter()
            .map(|record| serialize(record.id, record.status_id))
            .collect(),
    )))
}

pub async fn show(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    user.require_scope(&["read", "read:filters"])?;
    let id = crate::app::controllers::api::base_controller::parse_id(&id)?;

    let record = CustomFilterStatus::find_for_account(state.reading(), user.account_id, id).await?;
    Ok(Json(serialize(record.id, record.status_id)))
}

pub async fn create(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(filter_id): Path<String>,
    request: axum::extract::Request,
) -> AppResult<Json<Value>> {
    user.require_scope(&["write", "write:filters"])?;
    let filter_id = crate::app::controllers::api::base_controller::parse_id(&filter_id)?;

    let filter =
        FilterRecord::find_for_account(state.reading(), user.account_id, filter_id).await?;
    let params: StatusParams = crate::vendor::action_controller::Parameters::from_request(request)
        .await?
        .deserialize()?;
    let status_id = match params.status_id.as_ref() {
        Some(Value::String(text)) => crate::vendor::ruby_coerce::to_i(text),
        Some(Value::Number(number)) => number.as_i64().unwrap_or(0),
        _ => 0,
    };

    let mut redis = state.redis.clone();
    let record =
        CustomFilterStatus::create(state.writing(), &mut redis, filter.filter.id, status_id)
            .await?;

    Ok(Json(serialize(record.id, record.status_id)))
}

pub async fn destroy(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    user.require_scope(&["write", "write:filters"])?;
    let id = crate::app::controllers::api::base_controller::parse_id(&id)?;

    let record = CustomFilterStatus::find_for_account(state.reading(), user.account_id, id).await?;
    let mut redis = state.redis.clone();
    record.destroy(state.writing(), &mut redis).await?;

    Ok(Json(Value::Object(Map::new())))
}
