use axum::extract::{Path, RawQuery, State};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Map, Value};

use crate::app::controllers::concerns::api::pagination::{self, Params, DEFAULT_STATUSES_LIMIT};
use crate::auth::CurrentUser;
use crate::error::AppResult;
use crate::models::media_attachment::MediaAttachmentRow;
use crate::models::scheduled_status::ScheduledStatus;
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer, AppState};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/scheduled_statuses", get(index))
        .route(
            "/api/v1/scheduled_statuses/{id}",
            get(show).patch(update).put(update).delete(destroy),
        )
}

#[derive(Debug, Default, Deserialize)]
pub struct ScheduleParams {
    pub scheduled_at: Option<String>,
}

pub async fn serialize(state: &AppState, record: &ScheduledStatus) -> AppResult<Value> {
    let renderer = crate::app::lib::inline_renderer::Renderer::shared();
    let media = MediaAttachmentRow::for_scheduled_status(state.reading(), record.id).await?;

    Ok(ap_serializer::render_rest(
        &rest_serializer::scheduled_status(&rest_serializer::ScheduledStatus {
            id: record.id,
            scheduled_at: record.scheduled_at.map(|at| at.and_utc()),
            params: record.params.clone().unwrap_or(Value::Object(Map::new())),
            media_attachments: media
                .iter()
                .map(|attachment| {
                    rest_serializer::media_attachment(
                        &renderer.ctx,
                        &attachment.facts(&renderer.paperclip, false),
                    )
                })
                .collect(),
        }),
    ))
}

pub async fn index(
    State(state): State<AppState>,
    user: CurrentUser,
    RawQuery(raw): RawQuery,
) -> AppResult<Response> {
    user.require_scope(&["read", "read:statuses"])?;

    let params = Params::from_query(raw.as_deref());
    params.require_valid()?;
    let limit = params.limit(DEFAULT_STATUSES_LIMIT, None);
    let page = crate::models::concerns::paginable::to_a_paginated_by_id(limit, params.cursor(), 2);

    let sql = format!(
        "SELECT {} FROM scheduled_statuses WHERE account_id = $1{}",
        crate::models::scheduled_status::COLUMNS,
        page.sql
    );
    let mut query =
        sqlx::query_as::<_, ScheduledStatus>(sqlx::AssertSqlSafe(&*sql)).bind(user.account_id);
    for bind in &page.binds {
        query = query.bind(*bind);
    }
    let mut rows = query.fetch_all(state.reading()).await?;
    if page.reverse_after_fetch {
        rows.reverse();
    }

    let mut documents = Vec::with_capacity(rows.len());
    for record in &rows {
        documents.push(serialize(&state, record).await?);
    }

    let renderer = crate::app::lib::inline_renderer::Renderer::shared();
    let ids: Vec<i64> = rows.iter().map(|row| row.id).collect();
    let window = pagination::window(
        &renderer.routes().api_v1_scheduled_statuses_url(),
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

pub async fn show(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    user.require_scope(&["read", "read:statuses"])?;
    let id = crate::auth::parse_id(&id)?;

    let record = ScheduledStatus::find_for_account(state.reading(), user.account_id, id).await?;
    Ok(Json(serialize(&state, &record).await?))
}

pub async fn update(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
    request: axum::extract::Request,
) -> AppResult<Json<Value>> {
    user.require_scope(&["write", "write:statuses"])?;
    let id = crate::auth::parse_id(&id)?;

    let record = ScheduledStatus::find_for_account(state.reading(), user.account_id, id).await?;
    let params: ScheduleParams =
        crate::vendor::action_controller::Parameters::from_request(request)
            .await?
            .deserialize()?;

    let scheduled_at = match params.scheduled_at.as_deref() {
        None => record.scheduled_at,
        Some(raw) => crate::vendor::ruby_datetime::parse_activitypub_datetime(raw),
    };

    let updated = record
        .update_schedule(state.writing(), scheduled_at)
        .await?;
    Ok(Json(serialize(&state, &updated).await?))
}

pub async fn destroy(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    user.require_scope(&["write", "write:statuses"])?;
    let id = crate::auth::parse_id(&id)?;

    let record = ScheduledStatus::find_for_account(state.reading(), user.account_id, id).await?;
    record.destroy(state.writing()).await?;

    Ok(Json(Value::Object(Map::new())))
}
