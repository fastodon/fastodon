use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::Value;

use crate::app::controllers::api::v1::statuses::base_controller;
use crate::auth::AccessToken;
use crate::error::AppResult;
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer, AppState};

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/statuses/{status_id}/source", get(show))
}

pub async fn show(
    State(state): State<AppState>,
    user: AccessToken,
    Path(status_id): Path<String>,
) -> AppResult<Json<Value>> {
    let viewer_account_id = (user.user_id != 0).then_some(user.account_id);
    let status_id = crate::auth::parse_id(&status_id)?;
    let status = base_controller::set_status(&state, status_id, viewer_account_id).await?;
    user.require_scope(&["read", "read:statuses"])?;

    Ok(Json(ap_serializer::render_rest(
        &rest_serializer::status_source(&rest_serializer::StatusSource {
            id: status.id,
            text: Some(status.text.clone()),
            spoiler_text: Some(status.spoiler_text.clone()),
        }),
    )))
}
