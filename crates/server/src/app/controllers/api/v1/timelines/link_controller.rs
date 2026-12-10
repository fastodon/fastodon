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
use crate::error::{AppError, AppResult};
use crate::models::public_feed::{self, Extra, Options};
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/timelines/link", get(show))
}

pub fn carried(raw: Option<&str>) -> Vec<(String, String)> {
    query_pairs(raw)
        .into_iter()
        .filter(|(key, _)| matches!(key.as_str(), "url" | "limit"))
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
        with_replies: true,
        with_reblogs: true,
        local: false,
        remote: false,
        only_media: false,
    };

    let gate = topic_controller::resolve(
        &state,
        &headers,
        user.into_resource_owner(),
        options,
        "local_topic_feed_access",
        "remote_topic_feed_access",
    )
    .await?;

    let url = crate::app::controllers::concerns::api::pagination::param(&pairs, "url")
        .unwrap_or_default()
        .to_owned();

    let preview_card_id: Option<i64> = sqlx::query_scalar(
        "SELECT preview_cards.id FROM preview_cards \
         JOIN preview_card_trends ON preview_card_trends.preview_card_id = preview_cards.id \
         WHERE preview_cards.url = $1 AND preview_card_trends.allowed = TRUE LIMIT 1",
    )
    .bind(&url)
    .fetch_optional(state.reading())
    .await?;

    let preview_card_id = preview_card_id.ok_or(AppError::NotFound)?;

    let params = Params::from_query(raw.as_deref());
    params.require_valid()?;
    let limit = params.limit(DEFAULT_STATUSES_LIMIT, None);

    let extra = Extra {
        preview_card_id: Some(preview_card_id),
        discoverable: true,
        ..Extra::default()
    };

    let ids =
        match public_feed::build_with(options, gate.audience(), &extra, limit, params.cursor()) {
            Some(query) => public_feed::run(state.reading(), query).await?,
            None => Vec::new(),
        };

    let documents = base_controller::render_statuses(&state, &ids, gate.account_id()).await?;

    let mut response = (
        base_controller::pagination_headers(
            &crate::app::lib::inline_renderer::Renderer::shared()
                .routes()
                .api_v1_timelines_link_url(),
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
