use axum::extract::{Path, RawQuery, State};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use redis::AsyncCommands;
use serde::Deserialize;
use serde_json::{json, Map, Value};

use crate::app::controllers::concerns::api::pagination::{self, Params, DEFAULT_ACCOUNTS_LIMIT};
use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::models::notification_request::NotificationRequest;
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer, AppState};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/notifications/requests", get(index))
        .route("/api/v1/notifications/requests/merged", get(merged))
        .route("/api/v1/notifications/requests/accept", post(accept_bulk))
        .route("/api/v1/notifications/requests/dismiss", post(dismiss_bulk))
        .route("/api/v1/notifications/requests/{id}", get(show))
        .route("/api/v1/notifications/requests/{id}/accept", post(accept))
        .route("/api/v1/notifications/requests/{id}/dismiss", post(dismiss))
}

#[derive(Debug, Default, Deserialize)]
pub struct BulkParams {
    pub id: Option<Value>,
}

pub async fn serialize(state: &AppState, record: &NotificationRequest) -> AppResult<Value> {
    let renderer = crate::app::lib::inline_renderer::Renderer::shared();
    let mut redis = state.redis.clone();
    let from_account = record.from_account(state.reading()).await?;
    let account = crate::app::lib::inline_renderer::account_doc(
        state.reading(),
        &mut redis,
        renderer,
        &from_account,
        None,
    )
    .await?;

    let last_status = match record.last_status(state.reading()).await? {
        Some(status) => Some(
            crate::app::lib::inline_renderer::status_doc(
                state.reading(),
                &mut redis,
                renderer,
                &status,
                false,
                chrono::Utc::now(),
            )
            .await?,
        ),
        None => None,
    };

    Ok(ap_serializer::render_rest(
        &rest_serializer::notification_request(&rest_serializer::NotificationRequest {
            id: record.id,
            created_at: record.created_at.and_utc(),
            updated_at: record.updated_at.and_utc(),
            notifications_count: record.notifications_count,
            account: Some(account),
            last_status,
        }),
    ))
}

pub async fn index(
    State(state): State<AppState>,
    user: CurrentUser,
    RawQuery(raw): RawQuery,
) -> AppResult<Response> {
    user.require_scope(&["read", "read:notifications"])?;

    let params = Params::from_query(raw.as_deref());
    params.require_valid()?;
    let limit = params.limit(DEFAULT_ACCOUNTS_LIMIT, None);
    let cursor = params.cursor();

    let mut records = NotificationRequest::without_suspended(state.reading(), user.account_id)
        .await?
        .into_iter()
        .filter(|record| {
            cursor.max_id.is_none_or(|max_id| record.id < max_id)
                && cursor.since_id.is_none_or(|since_id| record.id > since_id)
                && cursor.min_id.is_none_or(|min_id| record.id > min_id)
        })
        .collect::<Vec<_>>();

    if cursor.is_min_id_paged() {
        records.sort_by_key(|record| record.id);
    }
    records.truncate(limit as usize);
    if cursor.is_min_id_paged() {
        records.sort_by_key(|record| std::cmp::Reverse(record.id));
    }

    let mut documents = Vec::with_capacity(records.len());
    for record in &records {
        documents.push(serialize(&state, record).await?);
    }

    let ids: Vec<i64> = records.iter().map(|record| record.id).collect();
    let window = pagination::window(
        &crate::app::lib::inline_renderer::Renderer::shared()
            .routes()
            .api_v1_notifications_requests_url(),
        &params,
        &ids,
        limit,
        true,
    );

    Ok((
        pagination::headers(window.next_path.as_deref(), window.prev_path.as_deref()),
        Json(Value::Array(documents)),
    )
        .into_response())
}

pub async fn merged(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Value>> {
    user.require_scope(&["read", "read:notifications"])?;

    let mut redis = state.redis.clone();
    let pending: Option<String> = redis
        .get(format!("notification_unfilter_jobs:{}", user.account_id))
        .await?;
    let pending = pending
        .map(|value| crate::vendor::ruby_coerce::to_i(&value))
        .unwrap_or(0);

    Ok(Json(json!({ "merged": pending <= 0 })))
}

pub async fn show(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    user.require_scope(&["read", "read:notifications"])?;
    let id = crate::auth::parse_id(&id)?;

    let record = set_request(&state, user.account_id, id).await?;
    Ok(Json(serialize(&state, &record).await?))
}

pub async fn accept(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    user.require_scope(&["write", "write:notifications"])?;
    let id = crate::auth::parse_id(&id)?;

    let record = set_request(&state, user.account_id, id).await?;
    let mut redis = state.redis.clone();
    crate::app::services::accept_notification_request_service::call(
        state.writing(),
        &mut redis,
        &record,
    )
    .await?;

    Ok(Json(Value::Object(Map::new())))
}

pub async fn dismiss(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    user.require_scope(&["write", "write:notifications"])?;
    let id = crate::auth::parse_id(&id)?;

    let record = set_request(&state, user.account_id, id).await?;
    let mut redis = state.redis.clone();
    crate::app::services::dismiss_notification_request_service::call(
        state.writing(),
        &mut redis,
        &record,
    )
    .await?;

    Ok(Json(Value::Object(Map::new())))
}

pub async fn accept_bulk(
    State(state): State<AppState>,
    user: CurrentUser,
    request: axum::extract::Request,
) -> AppResult<Json<Value>> {
    user.require_scope(&["write", "write:notifications"])?;
    let params: BulkParams = crate::vendor::action_controller::Parameters::from_request(request)
        .await?
        .deserialize()?;

    let mut redis = state.redis.clone();
    for record in set_requests(&state, user.account_id, params).await? {
        crate::app::services::accept_notification_request_service::call(
            state.writing(),
            &mut redis,
            &record,
        )
        .await?;
    }

    Ok(Json(Value::Object(Map::new())))
}

pub async fn dismiss_bulk(
    State(state): State<AppState>,
    user: CurrentUser,
    request: axum::extract::Request,
) -> AppResult<Json<Value>> {
    user.require_scope(&["write", "write:notifications"])?;
    let params: BulkParams = crate::vendor::action_controller::Parameters::from_request(request)
        .await?
        .deserialize()?;

    let records = set_requests(&state, user.account_id, params).await?;
    let mut redis = state.redis.clone();
    crate::app::workers::perform_async(
        &mut redis,
        crate::app::workers::filtered_notification_cleanup(),
        vec![
            Value::from(user.account_id),
            Value::from(
                records
                    .iter()
                    .map(|record| record.from_account_id)
                    .collect::<Vec<_>>(),
            ),
        ],
    )
    .await?;
    for record in records {
        record.destroy(state.writing()).await?;
    }

    Ok(Json(Value::Object(Map::new())))
}

async fn set_request(state: &AppState, account_id: i64, id: i64) -> AppResult<NotificationRequest> {
    let record = NotificationRequest::find(state.reading(), id).await?;
    if record.account_id != account_id {
        return Err(AppError::NotFound);
    }
    Ok(record)
}

async fn set_requests(
    state: &AppState,
    account_id: i64,
    params: BulkParams,
) -> AppResult<Vec<NotificationRequest>> {
    let mut ids: Vec<i64> = match params.id {
        Some(Value::Array(values)) => values.iter().map(coerce_id).collect(),
        Some(value) => vec![coerce_id(&value)],
        None => Vec::new(),
    };
    ids.dedup();

    let mut records = Vec::new();
    for id in ids {
        match NotificationRequest::find(state.reading(), id).await {
            Ok(record) => {
                if record.account_id == account_id {
                    records.push(record);
                }
            }
            Err(AppError::NotFound) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(records)
}

fn coerce_id(value: &Value) -> i64 {
    match value {
        Value::String(text) => crate::vendor::ruby_coerce::to_i(text),
        Value::Number(number) => number.as_i64().unwrap_or(0),
        _ => 0,
    }
}
