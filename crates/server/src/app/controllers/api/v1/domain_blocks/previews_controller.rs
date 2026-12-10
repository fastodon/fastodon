use axum::extract::{RawQuery, State};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::Value;

use crate::auth::CurrentUser;
use crate::error::AppResult;
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer, AppState};

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/domain_blocks/preview", get(show))
}

pub async fn show(
    State(state): State<AppState>,
    user: CurrentUser,
    RawQuery(raw): RawQuery,
) -> AppResult<Json<Value>> {
    user.require_scope(&["follow", "write", "write:blocks"])?;
    let params = crate::vendor::action_controller::Parameters::from_query(raw.as_deref())?;
    let domain =
        crate::vendor::addressable_host::normalize_domain(params.string("domain").as_deref())?;
    let preview = crate::app::presenters::domain_block_preview_presenter::DomainBlockPreview::load(
        state.reading(),
        user.account_id,
        domain.as_deref(),
    )
    .await?;
    Ok(Json(ap_serializer::render_rest(
        &rest_serializer::domain_block_preview(&preview),
    )))
}
