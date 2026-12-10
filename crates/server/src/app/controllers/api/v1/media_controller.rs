use axum::extract::{Path, Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::json;

use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::models::concerns::attachmentable::Storage;
use crate::models::media_attachment::{
    Binaries, LocalMediaChanges, MediaAttachmentRow, NewLocalMediaAttachment,
};
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/media", post(create))
        .route(
            "/api/v1/media/{id}",
            get(show).put(update).patch(update).delete(destroy),
        )
        .route("/api/v2/media", post(create_v2))
}

pub const PROCESSING_ERROR: &str = "Error processing thumbnail for uploaded media";

pub const IN_USAGE_ERROR: &str = "Media attachment is currently used by a status";

fn status_code_for(row: &MediaAttachmentRow) -> StatusCode {
    if row.is_not_processed() {
        StatusCode::PARTIAL_CONTENT
    } else {
        StatusCode::OK
    }
}

fn render(state: &AppState, row: &MediaAttachmentRow, status: StatusCode) -> Response {
    let renderer = &state.runtime.renderer;
    let document = crate::app::serializers::rest_serializer::media_attachment(
        &renderer.ctx,
        &row.facts(&renderer.paperclip, false),
    );
    (
        status,
        Json(crate::app::serializers::ap_serializer::render_rest(
            &document,
        )),
    )
        .into_response()
}

async fn unattached(
    state: &AppState,
    user: &CurrentUser,
    id: i64,
) -> AppResult<MediaAttachmentRow> {
    let row = MediaAttachmentRow::find_by_id(state.writing(), id)
        .await?
        .filter(|row| row.account_id == Some(user.account_id) && row.status_id.is_none())
        .ok_or(AppError::NotFound)?;
    Ok(row)
}

fn check_processing(row: &MediaAttachmentRow) -> Option<Response> {
    (row.processing == Some(3)).then(|| {
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({ "error": PROCESSING_ERROR })),
        )
            .into_response()
    })
}

pub async fn show(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Response> {
    user.require_scope(&["write", "write:media"])?;
    let id = crate::auth::parse_id(&id)?;
    let row = unattached(&state, &user, id).await?;
    if let Some(response) = check_processing(&row) {
        return Ok(response);
    }
    Ok(render(&state, &row, status_code_for(&row)))
}

pub async fn create(
    state: State<AppState>,
    user: CurrentUser,
    request: Request,
) -> AppResult<Response> {
    upload(state, user, request, false).await
}

pub async fn create_v2(
    state: State<AppState>,
    user: CurrentUser,
    request: Request,
) -> AppResult<Response> {
    upload(state, user, request, true).await
}

async fn upload(
    State(state): State<AppState>,
    user: CurrentUser,
    request: Request,
    delay_processing: bool,
) -> AppResult<Response> {
    user.require_scope(&["write", "write:media"])?;

    let params = Parameters::from_request(request).await?;
    let binaries = Binaries::resolve(&state.env);
    let backend = state.runtime.storage_backend()?;
    let storage = Storage {
        options: &state.runtime.renderer.paperclip,
        store: &backend,
    };

    let file = params.file("file");
    let thumbnail = params.file("thumbnail");
    let new = NewLocalMediaAttachment {
        id: None,
        account_id: user.account_id,
        file: file.map(|file| (file.bytes.as_slice(), file.original_filename.as_str())),
        thumbnail: thumbnail.map(|file| (file.bytes.as_slice(), file.original_filename.as_str())),
        description: params.string("description"),
        focus: params.string("focus"),
        delay_processing,
    };

    let row =
        match MediaAttachmentRow::create_local(state.writing(), &storage, &binaries, &new).await {
            Ok(row) => row,
            Err(AppError::Internal(message)) => {
                // `rescue Paperclip::Error => e; Rails.logger.error "#{e.class}: #{e.message}"`
                tracing::error!(error = %message, "media processing failed");
                return Ok((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({ "error": PROCESSING_ERROR })),
                )
                    .into_response());
            }
            Err(other) => return Err(other),
        };

    let mut redis = state.redis.clone();
    row.enqueue_processing(&mut redis).await?;

    let status = if delay_processing {
        if row.is_not_processed() {
            StatusCode::ACCEPTED
        } else {
            StatusCode::OK
        }
    } else {
        StatusCode::OK
    };

    Ok(render(&state, &row, status))
}

pub async fn update(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
    request: Request,
) -> AppResult<Response> {
    user.require_scope(&["write", "write:media"])?;
    let id = crate::auth::parse_id(&id)?;
    let mut row = unattached(&state, &user, id).await?;
    if let Some(response) = check_processing(&row) {
        return Ok(response);
    }

    let params = Parameters::from_request(request).await?;
    let binaries = Binaries::resolve(&state.env);
    let backend = state.runtime.storage_backend()?;
    let storage = Storage {
        options: &state.runtime.renderer.paperclip,
        store: &backend,
    };

    let thumbnail = params.file("thumbnail");
    let changes = LocalMediaChanges {
        description: params.string("description"),
        focus: params.string("focus"),
        thumbnail: thumbnail.map(|file| (file.bytes.as_slice(), file.original_filename.as_str())),
    };
    row.update_local(state.writing(), &storage, &binaries, &changes)
        .await?;

    Ok(render(&state, &row, status_code_for(&row)))
}

pub async fn destroy(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Response> {
    user.require_scope(&["write", "write:media"])?;
    let id = crate::auth::parse_id(&id)?;

    let row = MediaAttachmentRow::find_by_id(state.writing(), id)
        .await?
        .filter(|row| row.account_id == Some(user.account_id))
        .ok_or(AppError::NotFound)?;

    if row.status_id.is_some() {
        return Ok((
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({ "error": IN_USAGE_ERROR })),
        )
            .into_response());
    }

    let backend = state.runtime.storage_backend()?;
    let storage = Storage {
        options: &state.runtime.renderer.paperclip,
        store: &backend,
    };
    let mut redis = state.redis.clone();
    row.destroy(
        state.writing(),
        &mut redis,
        &storage,
        state.runtime.cache_buster_enabled,
    )
    .await?;

    Ok(Json(json!({})).into_response())
}
