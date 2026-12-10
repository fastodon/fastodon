use axum::extract::{RawQuery, State};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};

use crate::app::controllers::concerns::api::caching_concern;
use crate::app::services::activitypub_context;
use crate::auth::OptionalCurrentUser;
use crate::error::{AppError, AppResult};
use crate::models::concerns::attachmentable::Storage;
use crate::{app::serializers::ap_serializer, AppState};

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/accounts/lookup", get(show))
}

pub async fn show(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    RawQuery(raw): RawQuery,
) -> AppResult<Response> {
    user.require_scope(&["read", "read:accounts"])?;
    let viewer_account_id = user.resource_owner().map(|user| user.account_id);

    let acct =
        crate::app::controllers::concerns::api::pagination::query_param(raw.as_deref(), "acct")
            .unwrap_or_default();

    let account = set_account(&state, &acct)
        .await?
        .ok_or(AppError::NotFound)?;

    let renderer = crate::app::lib::inline_renderer::Renderer::shared();
    let mut redis = state.redis.clone();
    let doc = crate::app::lib::inline_renderer::account_doc(
        state.reading(),
        &mut redis,
        renderer,
        &account,
        viewer_account_id,
    )
    .await?;

    let mut response = Json(ap_serializer::render_rest(&doc)).into_response();
    if viewer_account_id.is_none() {
        caching_concern::cache_if_unauthenticated(&mut response);
    }
    Ok(response)
}

async fn set_account(
    state: &AppState,
    acct: &str,
) -> AppResult<Option<crate::models::account::AccountRow>> {
    let runtime = state.runtime.clone();
    let now = chrono::Utc::now();
    let date = activitypub_context::http_date(now);
    let loader = runtime.loader(&date);
    let mut redis = state.redis.clone();
    let mut context = runtime.context(state.writing(), &mut redis, &loader, &date, now);
    let store = runtime.storage_backend()?;
    let storage = Storage {
        options: &runtime.renderer.paperclip,
        store: &store,
    };

    let outcome = crate::app::services::resolve_account_service::call(
        &mut context,
        &storage,
        acct,
        &crate::app::services::resolve_account_service::Options {
            skip_webfinger: true,
            ..Default::default()
        },
    )
    .await?;

    match outcome {
        Ok(account) => Ok(account.filter(|account| !account.decision(false).is_deleted())),
        Err(_) => Ok(None),
    }
}
