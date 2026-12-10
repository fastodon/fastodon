use axum::extract::{Path, State};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::Value;

use crate::app::controllers::api::v1::statuses::base_controller;
use crate::app::controllers::concerns::api::caching_concern;
use crate::app::controllers::concerns::async_refreshes_concern;
use crate::auth::OptionalCurrentUser;
use crate::error::{AppError, AppResult};
use crate::models::async_refresh::AsyncRefresh;
use crate::models::concerns::status::threading_concern;
use crate::models::status::StatusRow;
use crate::AppState;

pub const CONTEXT_LIMIT: i64 = 4_096;

pub const ANCESTORS_LIMIT: i64 = 40;

pub const DESCENDANTS_LIMIT: i64 = 60;

pub const DESCENDANTS_DEPTH_LIMIT: i64 = 20;

pub const RETRY_SECONDS: i64 = 5;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/statuses/{status_id}/context", get(show))
}

pub fn refresh_key(status_id: i64) -> String {
    format!("context:{status_id}:refresh")
}

pub async fn show(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    Path(status_id): Path<String>,
) -> AppResult<Response> {
    user.require_scope(&["read", "read:statuses"])?;
    let viewer_account_id = user.resource_owner().map(|user| user.account_id);
    let status_id = crate::auth::parse_id(&status_id)?;

    base_controller::set_status(&state, status_id, viewer_account_id).await?;
    let status = StatusRow::find(state.reading(), status_id).await?;

    let (ancestors_limit, descendants_limit, descendants_depth_limit) =
        if viewer_account_id.is_none() {
            (
                ANCESTORS_LIMIT,
                DESCENDANTS_LIMIT,
                Some(DESCENDANTS_DEPTH_LIMIT),
            )
        } else {
            (CONTEXT_LIMIT, CONTEXT_LIMIT, None)
        };

    let mut redis = state.redis.clone();
    let ancestors = threading_concern::ancestors(
        state.reading(),
        &mut redis,
        &status,
        ancestors_limit,
        viewer_account_id,
    )
    .await?;
    let descendants = threading_concern::descendants(
        state.reading(),
        &status,
        descendants_limit,
        viewer_account_id,
        descendants_depth_limit,
    )
    .await?;

    let mut ancestor_documents = Vec::with_capacity(ancestors.len());
    for row in &ancestors {
        ancestor_documents.push(render_status(&state, row.id, viewer_account_id).await?);
    }
    let mut descendant_documents = Vec::with_capacity(descendants.len());
    for row in &descendants {
        descendant_documents.push(render_status(&state, row.id, viewer_account_id).await?);
    }

    let body = serde_json::json!({
        "ancestors": Value::Array(ancestor_documents),
        "descendants": Value::Array(descendant_documents),
    });

    let mut response = Json(body).into_response();

    let key = refresh_key(status.id);
    let refresh = if AsyncRefresh::exists(&mut redis, &key).await? {
        Some(AsyncRefresh::new(&mut redis, &key).await?)
    } else {
        None
    };

    match refresh {
        Some(refresh) if refresh.is_running() => {
            attach_refresh_header(&state, &mut response, &refresh)?;
        }
        _ => {
            if viewer_account_id.is_some()
                && status
                    .should_fetch_replies(state.reading(), chrono::Utc::now())
                    .await?
            {
                let created = AsyncRefresh::create(&mut redis, &key, true).await?;
                attach_refresh_header(&state, &mut response, &created)?;

                let batch = crate::models::worker_batch::WorkerBatch::new(None);
                batch.connect(&mut redis, &key, 1.0).await?;
                batch
                    .within(|batch| async {
                        let mut redis = state.redis.clone();
                        crate::app::workers::perform_async(
                            &mut redis,
                            crate::app::workers::activitypub_fetch_all_replies(),
                            vec![
                                Value::from(status.id),
                                serde_json::json!({ "batch_id": batch.id() }),
                            ],
                        )
                        .await
                    })
                    .await?;
            }
        }
    }

    if viewer_account_id.is_none() {
        caching_concern::cache_if_unauthenticated(&mut response);
    }
    Ok(response)
}

fn attach_refresh_header(
    state: &AppState,
    response: &mut Response,
    refresh: &AsyncRefresh,
) -> AppResult<()> {
    let secret = crate::config::env::presence(&state.env, "SECRET_KEY_BASE")
        .ok_or_else(|| AppError::Internal("SECRET_KEY_BASE is required".to_owned()))?;
    async_refreshes_concern::add_async_refresh_header(response, refresh, secret, RETRY_SECONDS)
}

async fn render_status(
    state: &AppState,
    status_id: i64,
    viewer_account_id: Option<i64>,
) -> AppResult<Value> {
    match viewer_account_id {
        Some(account_id) => {
            base_controller::render_status(state, status_id, account_id, &Default::default()).await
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
