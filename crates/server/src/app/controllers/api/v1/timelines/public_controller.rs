use crate::app::controllers::concerns::api::pagination::param_truthy;
use axum::extract::{RawQuery, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::Value;

use crate::app::controllers::api::v1::timelines::{base_controller, topic_controller};
use crate::app::controllers::concerns::api::caching_concern;
use crate::app::controllers::concerns::api::pagination::{
    query_pairs, Params, DEFAULT_STATUSES_LIMIT,
};
use crate::auth::OptionalCurrentUser;
use crate::error::AppResult;
use crate::models::public_feed::{self, Options};
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/timelines/public", get(show))
}

pub fn carried(raw: Option<&str>) -> Vec<(String, String)> {
    query_pairs(raw)
        .into_iter()
        .filter(|(key, _)| matches!(key.as_str(), "local" | "remote" | "limit" | "only_media"))
        .collect()
}

pub async fn show(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    headers: HeaderMap,
    RawQuery(raw): RawQuery,
) -> AppResult<Response> {
    user.require_scope(&["read", "read:statuses"])?;

    let pairs = query_pairs(raw.as_deref());
    let options = Options {
        with_replies: false,
        with_reblogs: false,
        local: param_truthy(&pairs, "local"),
        remote: param_truthy(&pairs, "remote"),
        only_media: param_truthy(&pairs, "only_media"),
    };

    let gate = topic_controller::resolve(
        &state,
        &headers,
        user.into_resource_owner(),
        options,
        "local_live_feed_access",
        "remote_live_feed_access",
    )
    .await?;

    let params = Params::from_query(raw.as_deref());
    params.require_valid()?;
    let limit = params.limit(DEFAULT_STATUSES_LIMIT, None);

    let ids = match public_feed::build(options, gate.audience(), limit, params.cursor()) {
        Some(query) => public_feed::run(state.reading(), query).await?,
        None => Vec::new(),
    };

    let documents = base_controller::render_statuses(&state, &ids, gate.account_id()).await?;

    let mut response = (
        base_controller::pagination_headers(
            &crate::app::lib::inline_renderer::Renderer::shared()
                .routes()
                .api_v1_timelines_public_url(),
            &carried(raw.as_deref()),
            &ids,
        ),
        Json(Value::Array(documents)),
    )
        .into_response();

    if gate.account_id().is_none() {
        caching_concern::cache_if_unauthenticated(&mut response);
    }
    Ok(response)
}
