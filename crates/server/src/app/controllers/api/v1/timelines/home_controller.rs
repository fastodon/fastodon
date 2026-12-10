use axum::extract::{RawQuery, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::Value;

use crate::app::controllers::api::v1::timelines::base_controller;
use crate::app::controllers::concerns::api::pagination::{
    query_pairs, Params, DEFAULT_STATUSES_LIMIT,
};
use crate::app::controllers::concerns::async_refreshes_concern;
use crate::auth::CurrentUser;
use crate::error::AppResult;
use crate::models::feed;
use crate::AppState;

pub const RETRY_SECONDS: i64 = 5;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/timelines/home", get(show))
}

const FILTERS: [&str; 4] = [
    "exclude_direct",
    "exclude_reblogs",
    "exclude_quotes",
    "exclude_replies",
];

pub fn carried(raw: Option<&str>) -> Vec<(String, String)> {
    query_pairs(raw)
        .into_iter()
        .filter(|(key, _)| key == "local" || key == "limit" || FILTERS.contains(&key.as_str()))
        .collect()
}

pub async fn show(
    State(state): State<AppState>,
    user: CurrentUser,
    RawQuery(raw): RawQuery,
) -> AppResult<Response> {
    user.require_scope(&["read", "read:statuses"])?;

    let params = Params::from_query(raw.as_deref());
    params.require_valid()?;
    let limit = params.limit(DEFAULT_STATUSES_LIMIT, None);

    let mut redis = state.redis.clone();
    let carried = carried(raw.as_deref());
    let filters = FILTERS.map(|filter| carried.iter().any(|(key, _)| key == filter));
    let filtered = filters.iter().any(|&enabled| enabled);
    let redis_limit = if filtered { -1 } else { limit };
    let ids = feed::get(
        &mut redis,
        feed::Kind::Home,
        user.account_id,
        &redis_limit.to_string(),
        params.max_id.as_deref(),
        params.since_id.as_deref(),
        params.min_id.as_deref(),
    )
    .await?;
    let ids = if filtered {
        let ascending = params
            .min_id
            .as_deref()
            .is_some_and(|id| !id.trim().is_empty());
        let mut kept: Vec<i64> = sqlx::query_scalar(
            "SELECT id FROM statuses WHERE id = ANY($1) AND deleted_at IS NULL
             AND (NOT $2 OR visibility <> 3)
             AND (NOT $3 OR reblog_of_id IS NULL)
             AND (NOT $4 OR NOT EXISTS (SELECT 1 FROM quotes WHERE status_id = statuses.id))
             AND (NOT $5 OR in_reply_to_id IS NULL OR in_reply_to_id = $6)
             ORDER BY CASE WHEN $7 THEN id END ASC, id DESC LIMIT $8",
        )
        .bind(&ids)
        .bind(filters[0])
        .bind(filters[1])
        .bind(filters[2])
        .bind(filters[3])
        .bind(user.account_id)
        .bind(ascending)
        .bind(limit)
        .fetch_all(state.reading())
        .await?;
        if ascending {
            kept.reverse();
        }
        kept
    } else {
        feed::kept_ids(state.reading(), &ids).await?
    };

    let documents = base_controller::render_statuses(&state, &ids, Some(user.account_id)).await?;
    let refresh = feed::regeneration_refresh(&mut redis, user.account_id).await?;
    let regenerating = feed::is_regenerating(&mut redis, user.account_id).await?;

    let status = if regenerating {
        StatusCode::PARTIAL_CONTENT
    } else {
        StatusCode::OK
    };

    let mut response = (
        status,
        base_controller::pagination_headers(
            &crate::app::lib::inline_renderer::Renderer::shared()
                .routes()
                .api_v1_timelines_home_url(),
            &carried,
            &ids,
        ),
        Json(Value::Array(documents)),
    )
        .into_response();

    if refresh.is_running() {
        async_refreshes_concern::add_async_refresh_header(
            &mut response,
            &refresh,
            crate::config::env::get(&state.env, "SECRET_KEY_BASE").unwrap_or_default(),
            RETRY_SECONDS,
        )?;
    }

    Ok(response)
}
