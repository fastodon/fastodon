use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Map, Value};

use crate::auth::CurrentUser;
use crate::error::AppResult;
use crate::models::custom_filter::{FilterKeyword, FilterRecord};
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer, AppState};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/v2/filters/{filter_id}/keywords",
            get(index).post(create),
        )
        .route(
            "/api/v2/filters/keywords/{id}",
            get(show).patch(update).put(update).delete(destroy),
        )
}

#[derive(Debug, Default, Deserialize)]
pub struct KeywordParams {
    pub keyword: Option<String>,
    pub whole_word: Option<Value>,
}

pub fn serialize(record: &FilterKeyword) -> Value {
    ap_serializer::render_rest(&rest_serializer::filter_keyword(
        &rest_serializer::FilterKeyword {
            id: record.id,
            keyword: Some(record.keyword.clone()),
            whole_word: record.whole_word,
        },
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
    let keywords = FilterKeyword::for_filter(state.reading(), filter.filter.id).await?;

    Ok(Json(Value::Array(keywords.iter().map(serialize).collect())))
}

pub async fn show(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    user.require_scope(&["read", "read:filters"])?;
    let id = crate::app::controllers::api::base_controller::parse_id(&id)?;

    let keyword = FilterKeyword::find_for_account(state.reading(), user.account_id, id).await?;
    Ok(Json(serialize(&keyword)))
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
    let params: KeywordParams = crate::vendor::action_controller::Parameters::from_request(request)
        .await?
        .deserialize()?;
    let mut redis = state.redis.clone();

    let keyword = FilterKeyword::create(
        state.writing(),
        &mut redis,
        user.account_id,
        filter.filter.id,
        params.keyword.as_deref().unwrap_or_default(),
        params
            .whole_word
            .as_ref()
            .is_none_or(crate::vendor::active_model::truthy_json),
    )
    .await?;

    Ok(Json(serialize(&keyword)))
}

pub async fn update(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
    request: axum::extract::Request,
) -> AppResult<Json<Value>> {
    user.require_scope(&["write", "write:filters"])?;
    let id = crate::app::controllers::api::base_controller::parse_id(&id)?;

    let keyword = FilterKeyword::find_for_account(state.reading(), user.account_id, id).await?;
    let params: KeywordParams = crate::vendor::action_controller::Parameters::from_request(request)
        .await?
        .deserialize()?;
    let mut redis = state.redis.clone();

    let updated = keyword
        .update(
            state.writing(),
            &mut redis,
            user.account_id,
            params.keyword.as_deref(),
            params
                .whole_word
                .as_ref()
                .map(crate::vendor::active_model::truthy_json),
        )
        .await?;

    Ok(Json(serialize(&updated)))
}

pub async fn destroy(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    user.require_scope(&["write", "write:filters"])?;
    let id = crate::app::controllers::api::base_controller::parse_id(&id)?;

    let keyword = FilterKeyword::find_for_account(state.reading(), user.account_id, id).await?;
    let mut redis = state.redis.clone();
    keyword
        .destroy(state.writing(), &mut redis, user.account_id)
        .await?;

    Ok(Json(Value::Object(Map::new())))
}
