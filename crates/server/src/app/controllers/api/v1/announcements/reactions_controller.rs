use axum::extract::{Path, State};
use axum::routing::put;
use axum::{Json, Router};
use serde_json::{Map, Value};

use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::models::announcement::Announcement;
use crate::models::announcement_reaction::AnnouncementReaction;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route(
        "/api/v1/announcements/{announcement_id}/reactions/{id}",
        put(update).patch(update).delete(destroy),
    )
}

fn require_enabled(state: &AppState) -> AppResult<()> {
    if !crate::models::announcement::reactions_allowed(&state.env) {
        return Err(AppError::InvalidParameter(
            "Emoji reactions are currently not supported on this server".to_owned(),
        ));
    }
    Ok(())
}

pub async fn update(
    State(state): State<AppState>,
    user: CurrentUser,
    Path((announcement_id, id)): Path<(String, String)>,
) -> AppResult<Json<Value>> {
    user.require_scope(&["write", "write:favourites"])?;
    require_enabled(&state)?;
    let announcement_id = crate::auth::parse_id(&announcement_id)?;

    let announcement = Announcement::find_published(state.reading(), announcement_id).await?;
    let mut redis = state.redis.clone();

    AnnouncementReaction::create(
        state.writing(),
        &mut redis,
        announcement.id,
        user.account_id,
        &id,
    )
    .await?;

    Ok(Json(Value::Object(Map::new())))
}

pub async fn destroy(
    State(state): State<AppState>,
    user: CurrentUser,
    Path((announcement_id, id)): Path<(String, String)>,
) -> AppResult<Json<Value>> {
    user.require_scope(&["write", "write:favourites"])?;
    require_enabled(&state)?;
    let announcement_id = crate::auth::parse_id(&announcement_id)?;

    let announcement = Announcement::find_published(state.reading(), announcement_id).await?;
    let mut redis = state.redis.clone();

    let reaction = AnnouncementReaction::find_by_triple(
        state.reading(),
        announcement.id,
        user.account_id,
        &id,
    )
    .await?;
    reaction.destroy(state.writing(), &mut redis, false).await?;

    Ok(Json(Value::Object(Map::new())))
}
