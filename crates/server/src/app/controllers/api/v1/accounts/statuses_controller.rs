use axum::extract::{Path, RawQuery, State};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::Value;

use crate::app::controllers::concerns::api::caching_concern;
use crate::app::controllers::concerns::api::pagination::{self, Params, DEFAULT_STATUSES_LIMIT};
use crate::app::lib::account_statuses_filter::{self, Audience, Pagination, Scope};
use crate::auth::OptionalCurrentUser;
use crate::error::{AppError, AppResult};
use crate::AppState;

pub const FILTER_KEYS: [&str; 5] = [
    "pinned",
    "tagged",
    "only_media",
    "exclude_replies",
    "exclude_reblogs",
];

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/accounts/{account_id}/statuses", get(index))
}

pub async fn index(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    Path(account_id): Path<String>,
    RawQuery(raw): RawQuery,
) -> AppResult<Response> {
    user.require_scope(&["read", "read:statuses"])?;
    let viewer_account_id = user.resource_owner().map(|user| user.account_id);
    let account_id = crate::auth::parse_id(&account_id)?;

    let Some(account) =
        crate::models::account::find_available_by_id(state.reading(), account_id).await?
    else {
        return Err(AppError::NotFound);
    };

    let params = Params::from_query(raw.as_deref());
    params.require_valid()?;
    let limit = params.limit(DEFAULT_STATUSES_LIMIT, None);
    let cursor = params.cursor();
    let pairs = pagination::query_pairs(raw.as_deref());
    let value =
        |name: &str| crate::app::controllers::concerns::api::pagination::param(&pairs, name);

    let ids = if account.decision(false).is_unavailable() {
        Vec::new()
    } else {
        account_statuses_filter::results_paginated(
            state.reading(),
            account.id,
            viewer_account_id,
            account_statuses_filter::Params {
                pinned: value("pinned"),
                tagged: value("tagged"),
                only_media: value("only_media"),
                exclude_replies: value("exclude_replies"),
                exclude_reblogs: value("exclude_reblogs"),
                exclude_direct: None,
            },
            Audience::Public,
            Scope::default(),
            Pagination {
                limit,
                max_id: cursor.max_id,
                since_id: cursor.since_id,
                min_id: cursor.min_id,
            },
        )
        .await?
    };

    let mut documents: Vec<Value> = Vec::with_capacity(ids.len());
    for id in &ids {
        documents.push(render_status(&state, *id, viewer_account_id).await?);
    }

    let base = state
        .runtime
        .renderer
        .ctx
        .routes
        .api_v1_account_statuses_url(account.id);
    let carried: Vec<(String, String)> = std::iter::once("limit")
        .chain(FILTER_KEYS)
        .filter_map(|key| value(key).map(|value| (key.to_owned(), value.to_owned())))
        .collect();
    let window = pagination::window_with(&base, &carried, &ids, limit, true);

    let mut response = (
        pagination::headers(window.next_path.as_deref(), window.prev_path.as_deref()),
        Json(Value::Array(documents)),
    )
        .into_response();
    if viewer_account_id.is_none() {
        caching_concern::cache_if_unauthenticated(&mut response);
    }
    Ok(response)
}

async fn render_status(
    state: &AppState,
    status_id: i64,
    viewer_account_id: Option<i64>,
) -> AppResult<Value> {
    match viewer_account_id {
        Some(account_id) => {
            crate::app::controllers::api::v1::statuses::base_controller::render_status(
                state,
                status_id,
                account_id,
                &Default::default(),
            )
            .await
        }
        None => {
            let mut redis = state.redis.clone();
            crate::app::lib::inline_renderer::render_status(
                state.reading(),
                &mut redis,
                &state.runtime.renderer,
                status_id,
            )
            .await
        }
    }
}
