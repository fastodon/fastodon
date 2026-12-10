use crate::app::serializers::ap_serializer::Doc;
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer};
use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::auth::CurrentUser;
use crate::error::AppResult;
use crate::models::custom_filter::FilterRecord;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v2/filters", get(index).post(create))
        .route(
            "/api/v2/filters/{id}",
            get(show).patch(update).put(update).delete(destroy),
        )
}

fn filter_doc(record: &FilterRecord) -> Doc {
    let dto = rest_serializer::Filter {
        id: record.filter.id,
        title: Some(record.filter.phrase.clone()),
        context: record.filter.context.clone(),
        expires_at: record.filter.expires_at.map(|at| at.and_utc()),
        filter_action: Some(record.filter.filter_action().name().to_owned()),
        rules: Some(rest_serializer::FilterRules {
            keywords: record
                .keywords
                .iter()
                .map(|keyword| rest_serializer::FilterKeyword {
                    id: keyword.id,
                    keyword: Some(keyword.keyword.clone()),
                    whole_word: keyword.whole_word,
                })
                .collect(),
            statuses: record
                .statuses
                .iter()
                .map(|status| rest_serializer::FilterStatus {
                    id: status.id,
                    status_id: status.status_id,
                })
                .collect(),
        }),
    };
    rest_serializer::filter(&dto)
}

pub async fn index(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Value>> {
    user.require_scope(&["read", "read:filters"])?;
    let records = FilterRecord::for_account(state.writing(), user.account_id).await?;
    let docs: Vec<Doc> = records.iter().map(filter_doc).collect();
    Ok(Json(ap_serializer::render_rest_collection(&docs)))
}

pub async fn show(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    user.require_scope(&["read", "read:filters"])?;
    let id = crate::app::controllers::api::base_controller::parse_id(&id)?;
    let record = FilterRecord::find_for_account(state.writing(), user.account_id, id).await?;
    Ok(Json(ap_serializer::render_rest(&filter_doc(&record))))
}

pub async fn create(
    State(state): State<AppState>,
    user: CurrentUser,
    request: axum::extract::Request,
) -> AppResult<Json<Value>> {
    user.require_scope(&["write", "write:filters"])?;
    let body = Value::Object(
        crate::vendor::action_controller::Parameters::from_request(request)
            .await?
            .value,
    );
    let mut redis = state.redis.clone();
    let record = FilterRecord::create(state.writing(), &mut redis, user.account_id, &body).await?;
    Ok(Json(ap_serializer::render_rest(&filter_doc(&record))))
}

pub async fn update(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
    request: axum::extract::Request,
) -> AppResult<Json<Value>> {
    user.require_scope(&["write", "write:filters"])?;
    let id = crate::app::controllers::api::base_controller::parse_id(&id)?;
    let existing = FilterRecord::find_for_account(state.writing(), user.account_id, id).await?;
    let body = Value::Object(
        crate::vendor::action_controller::Parameters::from_request(request)
            .await?
            .value,
    );
    let mut redis = state.redis.clone();
    let updated = existing.update(state.writing(), &mut redis, &body).await?;
    Ok(Json(ap_serializer::render_rest(&filter_doc(&updated))))
}

pub async fn destroy(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    user.require_scope(&["write", "write:filters"])?;
    let id = crate::app::controllers::api::base_controller::parse_id(&id)?;
    let existing = FilterRecord::find_for_account(state.writing(), user.account_id, id).await?;
    let mut redis = state.redis.clone();
    existing.destroy(state.writing(), &mut redis).await?;
    Ok(Json(json!({})))
}
