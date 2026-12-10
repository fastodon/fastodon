use axum::extract::{Path, State};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::Value;

use crate::app::controllers::api::v1::statuses::base_controller::{self, Overrides};
use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::models::mute::conversation;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/statuses/{status_id}/mute", post(create))
        .route("/api/v1/statuses/{status_id}/unmute", post(destroy))
}

pub async fn create(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(status_id): Path<String>,
) -> AppResult<Json<Value>> {
    let status_id = crate::auth::parse_id(&status_id)?;
    let status = base_controller::set_status(&state, status_id, Some(user.account_id)).await?;
    user.require_scope(&["write", "write:mutes"])?;

    let conversation_id = status.conversation_id.ok_or_else(|| {
        AppError::RawValidation(
            crate::app::controllers::api::v1::statuses_controller::MASTODON_VALIDATION_ERROR
                .to_owned(),
        )
    })?;

    conversation::mute_conversation(state.writing(), user.account_id, conversation_id).await?;

    Ok(Json(
        base_controller::render_status(
            &state,
            status.id,
            user.account_id,
            &Overrides {
                muted: Some(true),
                ..Overrides::default()
            },
        )
        .await?,
    ))
}

pub async fn destroy(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(status_id): Path<String>,
) -> AppResult<Json<Value>> {
    let status_id = crate::auth::parse_id(&status_id)?;
    let status = base_controller::set_status(&state, status_id, Some(user.account_id)).await?;
    user.require_scope(&["write", "write:mutes"])?;

    let conversation_id = status.conversation_id.ok_or_else(|| {
        AppError::RawValidation(
            crate::app::controllers::api::v1::statuses_controller::MASTODON_VALIDATION_ERROR
                .to_owned(),
        )
    })?;

    conversation::unmute_conversation(state.writing(), user.account_id, conversation_id).await?;

    Ok(Json(
        base_controller::render_status(
            &state,
            status.id,
            user.account_id,
            &Overrides {
                muted: Some(false),
                ..Overrides::default()
            },
        )
        .await?,
    ))
}
