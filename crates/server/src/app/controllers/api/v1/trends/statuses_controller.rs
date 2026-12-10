use axum::extract::{RawQuery, State};
use axum::http::header::VARY;
use axum::http::HeaderValue;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::Value;

use crate::app::controllers::api::v1::timelines::base_controller as timelines;
use crate::app::controllers::api::v1::trends::base_controller;
use crate::app::controllers::concerns::api::caching_concern;
use crate::app::controllers::concerns::api::pagination::{Params, DEFAULT_STATUSES_LIMIT};
use crate::auth::OptionalCurrentUser;
use crate::error::AppResult;
use crate::AppState;

pub const VARY_BY: &str = "Authorization, Accept-Language";

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/trends/statuses", get(index))
}

pub async fn index(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    RawQuery(raw): RawQuery,
) -> AppResult<Response> {
    show(state, user, raw, false).await
}

pub async fn show(
    state: AppState,
    user: OptionalCurrentUser,
    raw: Option<String>,
    admin: bool,
) -> AppResult<Response> {
    let viewer_account_id = user.resource_owner().map(|user| user.account_id);

    let params = Params::from_query(raw.as_deref());
    params.require_valid()?;
    let limit = params.limit(DEFAULT_STATUSES_LIMIT, None);
    let offset = crate::app::controllers::concerns::api::pagination::offset_param(raw.as_deref());

    let statuses = if admin {
        base_controller::admin_query(offset, limit)
            .statuses(state.reading())
            .await?
    } else if base_controller::enabled(&state).await? {
        base_controller::query(&state, viewer_account_id, offset, limit)
            .statuses(state.reading())
            .await?
    } else {
        Vec::new()
    };

    let ids: Vec<i64> = statuses.iter().map(|status| status.id).collect();
    let documents = timelines::render_statuses(&state, &ids, viewer_account_id).await?;

    let mut response = (
        base_controller::pagination_headers(
            &crate::app::lib::inline_renderer::Renderer::shared()
                .routes()
                .api_v1_trends_statuses_url(),
            &params,
            offset,
            limit,
            documents.len(),
        ),
        Json(Value::Array(documents)),
    )
        .into_response();

    response
        .headers_mut()
        .insert(VARY, HeaderValue::from_static(VARY_BY));
    if viewer_account_id.is_none() {
        caching_concern::cache_if_unauthenticated(&mut response);
    }
    Ok(response)
}
