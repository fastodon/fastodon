use axum::extract::{Path, State};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::Value;

use crate::app::controllers::api::v1::statuses::base_controller::{self, Overrides};
use crate::auth::CurrentUser;
use crate::error::AppResult;
use crate::models::bookmark::Bookmark;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/statuses/{status_id}/bookmark", post(create))
        .route("/api/v1/statuses/{status_id}/unbookmark", post(destroy))
}

pub async fn create(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(status_id): Path<String>,
) -> AppResult<Json<Value>> {
    let status_id = crate::auth::parse_id(&status_id)?;
    let status = base_controller::set_status(&state, status_id, Some(user.account_id)).await?;
    user.require_scope(&["write", "write:bookmarks"])?;

    let mut redis = state.redis.clone();

    if Bookmark::find_by_pair(state.reading(), user.account_id, status.id)
        .await?
        .is_none()
    {
        Bookmark::create(state.writing(), &mut redis, user.account_id, status.id).await?;
    }

    Ok(Json(
        base_controller::render_status(&state, status.id, user.account_id, &Overrides::default())
            .await?,
    ))
}

pub async fn destroy(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(status_id): Path<String>,
) -> AppResult<Json<Value>> {
    user.require_scope(&["write", "write:bookmarks"])?;
    let status_id = crate::auth::parse_id(&status_id)?;

    let mut redis = state.redis.clone();
    let bookmark = Bookmark::find_by_pair(state.reading(), user.account_id, status_id).await?;

    let status_id = match bookmark {
        Some(bookmark) => {
            let status_id = bookmark.status_id;
            bookmark.destroy(state.writing(), &mut redis).await?;
            status_id
        }
        None => {
            base_controller::set_status(&state, status_id, Some(user.account_id))
                .await?
                .id
        }
    };

    Ok(Json(
        base_controller::render_status(
            &state,
            status_id,
            user.account_id,
            &Overrides {
                bookmarked: Some(false),
                ..Overrides::default()
            },
        )
        .await?,
    ))
}
