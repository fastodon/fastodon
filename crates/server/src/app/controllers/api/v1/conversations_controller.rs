use axum::extract::{Path, RawQuery, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde_json::Value;

use crate::app::controllers::concerns::api::pagination::{self, Params};
use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::models::account_conversation::AccountConversation;
use crate::AppState;

pub const LIMIT: i64 = 20;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/conversations", get(index))
        .route("/api/v1/conversations/{id}", delete(destroy))
        .route("/api/v1/conversations/{id}/read", post(read))
        .route("/api/v1/conversations/{id}/unread", post(unread))
}

pub async fn index(
    State(state): State<AppState>,
    user: CurrentUser,
    RawQuery(raw): RawQuery,
) -> AppResult<Response> {
    user.require_scope(&["read", "read:statuses"])?;

    let params = Params::from_query(raw.as_deref());
    params.require_valid()?;

    let limit = params.limit(LIMIT, None);
    let cursor = params.cursor();
    let rows = AccountConversation::to_a_paginated_by_id(
        state.reading(),
        user.account_id,
        limit,
        cursor.max_id,
        cursor.since_id,
        cursor.min_id,
    )
    .await?;

    let renderer = crate::app::lib::inline_renderer::Renderer::shared();
    let mut redis = state.redis.clone();
    let now = chrono::Utc::now();
    let viewer = crate::app::lib::inline_renderer::Viewer::new(user.account_id, now);

    let mut documents = Vec::with_capacity(rows.len());
    for row in &rows {
        documents.push(crate::app::serializers::ap_serializer::render_rest(
            &crate::app::lib::inline_renderer::conversation_doc(
                state.reading(),
                &mut redis,
                renderer,
                row,
                Some(&viewer),
                now,
            )
            .await?,
        ));
    }

    let ids: Vec<i64> = rows
        .iter()
        .map(|row| row.last_status_id.unwrap_or_default())
        .collect();
    let window = pagination::window(
        &renderer.routes().api_v1_conversations_url(),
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

pub async fn read(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    set_unread(&state, &user, id, false).await
}

pub async fn unread(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    set_unread(&state, &user, id, true).await
}

async fn set_unread(
    state: &AppState,
    user: &CurrentUser,
    id: String,
    unread: bool,
) -> AppResult<Json<Value>> {
    user.require_scope(&["write", "write:conversations"])?;
    let id = crate::auth::parse_id(&id)?;
    owned(state, user, id).await?;

    sqlx::query("UPDATE account_conversations SET unread = $2 WHERE id = $1")
        .bind(id)
        .bind(unread)
        .execute(state.writing())
        .await?;

    let renderer = crate::app::lib::inline_renderer::Renderer::shared();
    let mut redis = state.redis.clone();
    Ok(Json(
        crate::app::lib::inline_renderer::render_conversation(
            state.reading(),
            &mut redis,
            renderer,
            id,
            Some(user.account_id),
            chrono::Utc::now(),
        )
        .await?,
    ))
}

pub async fn destroy(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Response> {
    user.require_scope(&["write", "write:conversations"])?;
    let id = crate::auth::parse_id(&id)?;
    owned(&state, &user, id).await?;

    sqlx::query("DELETE FROM account_conversations WHERE id = $1")
        .bind(id)
        .execute(state.writing())
        .await?;

    Ok((StatusCode::OK, Json(serde_json::json!({}))).into_response())
}

async fn owned(state: &AppState, user: &CurrentUser, id: i64) -> AppResult<AccountConversation> {
    let record = AccountConversation::find(state.reading(), id).await?;
    if record.account_id != user.account_id {
        return Err(AppError::NotFound);
    }
    Ok(record)
}
