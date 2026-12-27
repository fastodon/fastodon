use axum::extract::{Path, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{Map, Value};

use crate::auth::CurrentUser;
use crate::error::AppResult;
use crate::models::announcement::Announcement;
use crate::models::announcement_mute::AnnouncementMute;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/announcements", get(index))
        .route("/api/v1/announcements/{id}/dismiss", post(dismiss))
}

pub async fn index(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Value>> {
    user.require_user()?;
    let renderer = crate::app::lib::inline_renderer::Renderer::shared();
    let mut redis = state.redis.clone();
    let now = chrono::Utc::now();
    let viewer = crate::app::lib::inline_renderer::Viewer::new(user.account_id, now, &state.redis);

    let mut documents = Vec::new();
    for record in Announcement::published_chronological(state.reading()).await? {
        documents.push(crate::app::serializers::ap_serializer::render_rest(
            &crate::app::lib::inline_renderer::announcement_doc(
                state.reading(),
                &mut redis,
                renderer,
                &record,
                Some(&viewer),
                now,
            )
            .await?,
        ));
    }

    Ok(Json(Value::Array(documents)))
}

pub async fn dismiss(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    user.require_scope(&["write", "write:accounts"])?;
    let id = crate::auth::parse_id(&id)?;

    let announcement = Announcement::find_published(state.reading(), id).await?;
    AnnouncementMute::find_or_create(state.writing(), user.account_id, announcement.id).await?;

    Ok(Json(Value::Object(Map::new())))
}
