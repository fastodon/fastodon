use axum::extract::{Path, RawQuery, State};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};

use crate::app::controllers::api::v1::admin::trends::base_controller as admin_base;
use crate::app::controllers::api::v1::trends::{base_controller, tags_controller};
use crate::auth::OptionalCurrentUser;
use crate::error::AppResult;
use crate::models::tag::TagRow;
use crate::policies;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/admin/trends/tags", get(index))
        .route("/api/v1/admin/trends/tags/{id}/approve", post(approve))
        .route("/api/v1/admin/trends/tags/{id}/reject", post(reject))
}

pub async fn index(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    RawQuery(raw): RawQuery,
) -> AppResult<Response> {
    admin_base::authorize_read(&user)?;
    let admin = base_controller::manage_taxonomies(&state, &user).await?;
    tags_controller::show(state, user, raw, false, admin).await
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

async fn review(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    Path(id): Path<String>,
    trendable: bool,
) -> AppResult<Response> {
    admin_base::authorize_write(&user)?;
    user.admin()?.authorize(policies::tag::review)?;
    let id = crate::auth::parse_id(&id)?;

    let record = TagRow::find(state.reading(), id).await?;
    let record = record
        .update_review(
            state.writing(),
            &mut state.redis.clone(),
            None,
            None,
            Some(Some(trendable)),
            None,
            chrono::Utc::now().naive_utc(),
        )
        .await?;

    Ok(Json(
        crate::app::controllers::api::v1::admin::tags_controller::serialize(
            &state,
            &record,
            user.resource_owner().map(|user| user.account_id),
        )
        .await?,
    )
    .into_response())
}
