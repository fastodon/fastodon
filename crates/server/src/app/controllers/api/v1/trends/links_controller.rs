use axum::extract::{RawQuery, State};
use axum::http::header::VARY;
use axum::http::HeaderValue;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::Value;

use crate::app::controllers::api::v1::trends::base_controller;
use crate::app::controllers::concerns::api::caching_concern;
use crate::app::controllers::concerns::api::pagination::Params;
use crate::auth::OptionalCurrentUser;
use crate::error::AppResult;
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer, AppState};

pub const DEFAULT_LINKS_LIMIT: i64 = 10;
pub const VARY_BY: &str = "Authorization, Accept-Language";

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/trends/links", get(index))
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
    let limit = params.limit(DEFAULT_LINKS_LIMIT, None);
    let offset = crate::app::controllers::concerns::api::pagination::offset_param(raw.as_deref());

    let cards = if admin {
        base_controller::admin_query(offset, limit)
            .links(state.reading())
            .await?
    } else if base_controller::enabled(&state).await? {
        base_controller::query(&state, viewer_account_id, offset, limit)
            .links(state.reading())
            .await?
    } else {
        Vec::new()
    };

    let renderer = crate::app::lib::inline_renderer::Renderer::shared();
    let mut redis = state.redis.clone();
    let now = chrono::Utc::now();
    let mut documents = Vec::with_capacity(cards.len());
    for card in &cards {
        let history = crate::models::trends_history::History::new("links", card.id)
            .as_json(&mut redis, now)
            .await?;
        let facts = crate::app::lib::inline_renderer::preview_card_facts(
            state.reading(),
            &mut redis,
            renderer,
            card,
            card.url.clone(),
            None,
        )
        .await?;
        documents.push(ap_serializer::render_rest(&if admin {
            rest_serializer::admin_trends_link(
                &renderer.ctx,
                &facts,
                history,
                card.id,
                card.requires_review(state.reading()).await?,
            )
        } else {
            rest_serializer::trends_link(&renderer.ctx, &facts, history)
        }));
    }

    let mut response = (
        base_controller::pagination_headers(
            &renderer.routes().api_v1_trends_links_url(),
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
