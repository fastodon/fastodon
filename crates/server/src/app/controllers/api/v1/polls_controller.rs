use axum::extract::{Path, State};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};

use crate::app::controllers::concerns::api::caching_concern;
use crate::auth::OptionalCurrentUser;
use crate::error::{AppError, AppResult};
use crate::models::poll::PollRow;
use crate::policies::status_policy::StatusPolicyFacts;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/polls/{id}", get(show))
}

pub async fn show(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    Path(id): Path<String>,
) -> AppResult<Response> {
    user.require_scope(&["read", "read:statuses"])?;
    let viewer_account_id = user.resource_owner().map(|user| user.account_id);
    let id = crate::app::controllers::api::base_controller::parse_id(&id)?;

    let poll = set_poll(&state, id, viewer_account_id).await?;
    refresh_poll(&state, &poll, viewer_account_id).await?;

    let mut response = Json(render(&state, poll.id, viewer_account_id).await?).into_response();
    if viewer_account_id.is_none() {
        caching_concern::cache_if_unauthenticated(&mut response);
    }
    Ok(response)
}

pub async fn set_poll(
    state: &AppState,
    id: i64,
    viewer_account_id: Option<i64>,
) -> AppResult<PollRow> {
    let poll = match PollRow::find_optional(state.reading(), id).await? {
        Some(poll) => poll,
        None => return Err(AppError::NotFound),
    };

    let policy =
        StatusPolicyFacts::load(state.reading(), poll.status_id, viewer_account_id).await?;
    if !policy.show() {
        return Err(AppError::NotFound);
    }

    Ok(poll)
}

pub async fn refresh_poll(
    state: &AppState,
    poll: &PollRow,
    viewer_account_id: Option<i64>,
) -> AppResult<()> {
    let Some(account_id) = viewer_account_id else {
        return Ok(());
    };

    let now = chrono::Utc::now();
    let author = crate::models::account::find(state.reading(), poll.account_id).await?;
    if !poll
        .decision(!author.is_local())
        .possibly_stale(now.timestamp() as f64)
    {
        return Ok(());
    }

    let runtime = state.runtime.clone();
    let date = crate::app::services::activitypub_context::http_date(now);
    let loader = runtime.loader(&date);
    let mut redis = state.redis.clone();
    let mut context = runtime.context(state.writing(), &mut redis, &loader, &date, now);

    let store = runtime.storage_backend()?;
    let storage = crate::models::concerns::attachmentable::Storage {
        options: &runtime.renderer.paperclip,
        store: &store,
    };

    let draft = context.account_key_signer(account_id).await?;
    let signing =
        draft.map(crate::app::lib::http_signature_draft::HttpSignatureDraft::into_request_signer);
    let signer = signing.as_ref();
    let verifier =
        crate::app::services::activitypub_process_activity_service::DatabaseActorVerifier {
            pool: state.writing(),
            uris: &runtime.renderer.ctx.uris,
            tag_manager: &runtime.renderer.tag_manager,
            ostatus: &runtime.renderer.ctx.ostatus,
            loader: &loader,
            now,
        };

    crate::app::services::activitypub_fetch_remote_poll_service::call(
        &verifier,
        &mut context,
        &storage,
        poll,
        signer,
    )
    .await?;
    Ok(())
}

pub async fn render(
    state: &AppState,
    poll_id: i64,
    viewer_account_id: Option<i64>,
) -> AppResult<serde_json::Value> {
    let renderer = crate::app::lib::inline_renderer::Renderer::shared();
    let mut redis = state.redis.clone();

    crate::app::lib::inline_renderer::render_poll(
        state.reading(),
        &mut redis,
        renderer,
        poll_id,
        viewer_account_id,
        chrono::Utc::now(),
    )
    .await
}
