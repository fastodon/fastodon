use axum::extract::{Path, RawQuery, State};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::Value;

use crate::app::controllers::api::v1::timelines::base_controller;
use crate::app::controllers::concerns::api::pagination::{
    query_pairs, Params, DEFAULT_STATUSES_LIMIT,
};
use crate::auth::CurrentUser;
use crate::error::AppResult;
use crate::models::feed;
use crate::models::list::List;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/timelines/list/{id}", get(show))
}

pub fn carried(raw: Option<&str>) -> Vec<(String, String)> {
    query_pairs(raw)
        .into_iter()
        .filter(|(key, _)| key == "limit")
        .collect()
}

pub async fn show(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
) -> AppResult<Response> {
    user.require_scope(&["read", "read:lists"])?;
    let id = crate::auth::parse_id(&id)?;

    let list = List::find_for_account(state.reading(), user.account_id, id).await?;

    let params = Params::from_query(raw.as_deref());
    params.require_valid()?;
    let limit = params.limit(DEFAULT_STATUSES_LIMIT, None);

    let mut redis = state.redis.clone();
    let ids = feed::get(
        &mut redis,
        feed::Kind::List,
        list.id,
        &limit.to_string(),
        params.max_id.as_deref(),
        params.since_id.as_deref(),
        params.min_id.as_deref(),
    )
    .await?;
    let ids = feed::kept_ids(state.reading(), &ids).await?;

    let documents = base_controller::render_statuses(&state, &ids, Some(user.account_id)).await?;

    Ok((
        base_controller::pagination_headers(
            &crate::app::lib::inline_renderer::Renderer::shared()
                .routes()
                .api_v1_timelines_list_url(list.id),
            &carried(raw.as_deref()),
            &ids,
        ),
        Json(Value::Array(documents)),
    )
        .into_response())
}
