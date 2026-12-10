use axum::extract::{RawQuery, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::Value;

use crate::app::controllers::api::v1::suggestions_controller::suggestions;
use crate::app::controllers::concerns::api::pagination::{Params, DEFAULT_ACCOUNTS_LIMIT};
use crate::app::controllers::concerns::async_refreshes_concern;
use crate::auth::CurrentUser;
use crate::error::AppResult;
use crate::models::account;
use crate::models::async_refresh::AsyncRefresh;
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer, AppState};

pub const RETRY_SECONDS: i64 = 3;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v2/suggestions", get(index))
}

pub fn refresh_key(account_id: i64) -> String {
    format!("fasp:follow_recommendation:{account_id}")
}

pub async fn index(
    State(state): State<AppState>,
    user: CurrentUser,
    headers: HeaderMap,
    RawQuery(raw): RawQuery,
) -> AppResult<Response> {
    user.require_scope(&["read", "read:accounts"])?;

    let params = Params::from_query(raw.as_deref());
    params.require_valid()?;
    let limit = params.limit(DEFAULT_ACCOUNTS_LIMIT, None);
    let offset = crate::app::controllers::concerns::api::pagination::offset_param(raw.as_deref());

    let scheduled = schedule_fasp_retrieval(&state, &headers, user.account_id).await?;

    let renderer = crate::app::lib::inline_renderer::Renderer::shared();
    let mut redis = state.redis.clone();
    let mut documents = Vec::new();
    let suggestions = suggestions(&state, user.account_id, limit, offset).await?;
    let account_ids: Vec<i64> = suggestions
        .iter()
        .map(|suggestion| suggestion.account_id)
        .collect();
    let rows = account::find_in_order(state.reading(), &account_ids).await?;
    for (suggestion, row) in suggestions.iter().zip(rows) {
        let Some(row) = row else {
            continue;
        };
        let doc = crate::app::lib::inline_renderer::account_doc(
            state.reading(),
            &mut redis,
            renderer,
            &row,
            Some(user.account_id),
        )
        .await?;
        documents.push(ap_serializer::render_rest(&rest_serializer::suggestion(
            &rest_serializer::Suggestion {
                sources: suggestion.sources.clone(),
                account: doc,
            },
        )));
    }

    let mut response = Json(Value::Array(documents)).into_response();
    if let Some(refresh) = scheduled {
        async_refreshes_concern::add_async_refresh_header(
            &mut response,
            &refresh,
            crate::config::env::get(&state.env, "SECRET_KEY_BASE").unwrap_or_default(),
            RETRY_SECONDS,
        )?;
    }
    Ok(response)
}

async fn schedule_fasp_retrieval(
    state: &AppState,
    headers: &HeaderMap,
    account_id: i64,
) -> AppResult<Option<AsyncRefresh>> {
    let features = crate::support::mastodon::feature::enabled_features(
        state.runtime.config.experimental_features.as_deref(),
    );
    if !crate::support::mastodon::feature::feature_enabled("fasp", &features) {
        return Ok(None);
    }
    if headers
        .get(async_refreshes_concern::ASYNC_REFRESH_ID_HEADER)
        .is_some_and(|value| !value.is_empty())
    {
        return Ok(None);
    }

    let mut redis = state.redis.clone();
    let key = refresh_key(account_id);
    if AsyncRefresh::new(&mut redis, &key).await?.is_running() {
        return Ok(None);
    }

    let refresh = AsyncRefresh::create(&mut redis, &key, false).await?;
    crate::app::workers::perform_async(
        &mut redis,
        crate::app::workers::fasp_follow_recommendation(),
        vec![Value::from(account_id)],
    )
    .await?;
    Ok(Some(refresh))
}
