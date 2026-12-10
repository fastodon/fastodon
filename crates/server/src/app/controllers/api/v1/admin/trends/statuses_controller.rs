use axum::extract::{Path, RawQuery, State};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::Value;

use crate::app::controllers::api::v1::admin::trends::base_controller as admin_base;
use crate::app::controllers::api::v1::timelines::base_controller as timelines;
use crate::app::controllers::api::v1::trends::{base_controller, statuses_controller};
use crate::auth::OptionalCurrentUser;
use crate::error::{AppError, AppResult};
use crate::models::status::StatusRow;
use crate::policies;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/admin/trends/statuses", get(index))
        .route("/api/v1/admin/trends/statuses/{id}/approve", post(approve))
        .route("/api/v1/admin/trends/statuses/{id}/reject", post(reject))
}

pub async fn index(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    RawQuery(raw): RawQuery,
) -> AppResult<Response> {
    admin_base::authorize_read(&user)?;
    let admin = base_controller::manage_taxonomies(&state, &user).await?;
    statuses_controller::show(state, user, raw, admin).await
}

pub async fn approve(
    state: State<AppState>,
    user: OptionalCurrentUser,
    id: Path<String>,
) -> AppResult<Response> {
    review(state, user, id, true).await
}

pub async fn reject(
    state: State<AppState>,
    user: OptionalCurrentUser,
    id: Path<String>,
) -> AppResult<Response> {
    review(state, user, id, false).await
}

pub async fn requires_review(state: &AppState, record: &StatusRow) -> AppResult<bool> {
    if record.trendable.is_some() {
        return Ok(false);
    }
    let reviewed_at: Option<chrono::NaiveDateTime> =
        sqlx::query_scalar("SELECT reviewed_at FROM accounts WHERE id = $1")
            .bind(record.account_id)
            .fetch_one(state.reading())
            .await?;
    Ok(reviewed_at.is_none())
}

async fn review(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    Path(id): Path<String>,
    trendable: bool,
) -> AppResult<Response> {
    admin_base::authorize_write(&user)?;
    admin_base::pundit(&state, &user)
        .await?
        .authorize(policies::admin_status::review)?;
    let id = crate::auth::parse_id(&id)?;

    let record = StatusRow::find(state.reading(), id).await?;
    let record = record.set_trendable(state.writing(), trendable).await?;

    let viewer_account_id = user.resource_owner().map(|user| user.account_id);
    let mut documents = timelines::render_statuses(&state, &[record.id], viewer_account_id).await?;
    let mut document = documents
        .pop()
        .ok_or_else(|| AppError::Internal("the reviewed status did not render".to_owned()))?;

    let flag = requires_review(&state, &record).await?;
    if let Value::Object(map) = &mut document {
        map.insert("requires_review".to_owned(), Value::Bool(flag));
    }

    Ok(Json(document).into_response())
}
