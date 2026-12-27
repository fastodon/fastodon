use axum::extract::{Path, State};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::Value;

use crate::app::controllers::api::v1::statuses::base_controller::{self, Overrides};
use crate::auth::CurrentUser;
use crate::error::AppResult;
use crate::models::status_pin::StatusPin;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/statuses/{status_id}/pin", post(create))
        .route("/api/v1/statuses/{status_id}/unpin", post(destroy))
}

pub async fn create(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(status_id): Path<String>,
) -> AppResult<Json<Value>> {
    let status_id = crate::auth::parse_id(&status_id)?;
    let status = base_controller::set_status(&state, status_id, Some(user.account_id)).await?;
    user.require_scope(&["write", "write:accounts"])?;

    StatusPin::create(state.writing(), user.account_id, status.id).await?;
    distribute(&state, &status, user.account_id, true).await?;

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
    let status_id = crate::auth::parse_id(&status_id)?;
    let status = base_controller::set_status(&state, status_id, Some(user.account_id)).await?;
    user.require_scope(&["write", "write:accounts"])?;

    let mut redis = state.redis.clone();

    if let Some(pin) = StatusPin::find_by_pair(state.reading(), user.account_id, status.id).await? {
        pin.destroy(state.writing(), &mut redis).await?;
        distribute(&state, &status, user.account_id, false).await?;
    }

    Ok(Json(
        base_controller::render_status(&state, status.id, user.account_id, &Overrides::default())
            .await?,
    ))
}

async fn distribute(
    state: &AppState,
    status: &crate::models::status::StatusRow,
    account_id: i64,
    added: bool,
) -> AppResult<()> {
    let renderer = crate::app::lib::inline_renderer::Renderer::shared();
    let author = crate::models::account::find(state.reading(), status.account_id).await?;
    let record = crate::app::serializers::ap_serializer::FeaturedNote {
        status: crate::app::lib::inline_renderer::status_ref(status, &author, None),
    };
    let doc = if added {
        crate::app::serializers::ap_serializer::add_note(&renderer.ctx, &record)
    } else {
        crate::app::serializers::ap_serializer::remove_note(&renderer.ctx, &record)
    };

    let mut redis = state.redis.clone();
    crate::app::workers::perform_async(
        &mut redis,
        crate::app::workers::activitypub_raw_distribution(),
        vec![
            Value::from(crate::vendor::active_support_json::encode(
                &crate::app::serializers::ap_serializer::render(&doc),
            )),
            Value::from(account_id),
        ],
    )
    .await?;
    Ok(())
}
