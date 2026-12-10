use axum::extract::{Path, State};
use axum::response::Response;
use axum::routing::get;
use axum::Router;

use crate::app::controllers::activitypub::base_controller::{self, Options, Resolved};
use crate::app::controllers::concerns::account_owned_concern::Param;
use crate::app::presenters::activitypub_presenter::collection_presenter::Collection;
use crate::app::serializers::ap_serializer as ap;
use crate::error::{AppError, AppResult};
use crate::models::status::StatusRow;
use crate::policies::status_policy::StatusPolicyFacts;
use crate::support::action_dispatch::request::RequestEnv;
use crate::AppState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Likes,
    Shares,
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/users/{account_username}/statuses/{status_id}/likes",
            get(likes_by_username),
        )
        .route(
            "/users/{account_username}/statuses/{status_id}/shares",
            get(shares_by_username),
        )
        .route(
            "/ap/users/{account_id}/statuses/{status_id}/likes",
            get(likes_by_account_id),
        )
        .route(
            "/ap/users/{account_id}/statuses/{status_id}/shares",
            get(shares_by_account_id),
        )
}

async fn likes_by_username(
    State(state): State<AppState>,
    Path((username, status_id)): Path<(String, String)>,
    env: RequestEnv,
) -> AppResult<Response> {
    index(
        &state,
        Param::Username(&username),
        &status_id,
        &env,
        Kind::Likes,
    )
    .await
}

async fn shares_by_username(
    State(state): State<AppState>,
    Path((username, status_id)): Path<(String, String)>,
    env: RequestEnv,
) -> AppResult<Response> {
    index(
        &state,
        Param::Username(&username),
        &status_id,
        &env,
        Kind::Shares,
    )
    .await
}

async fn likes_by_account_id(
    State(state): State<AppState>,
    Path((account_id, status_id)): Path<(String, String)>,
    env: RequestEnv,
) -> AppResult<Response> {
    index(
        &state,
        Param::IdString(&account_id),
        &status_id,
        &env,
        Kind::Likes,
    )
    .await
}

async fn shares_by_account_id(
    State(state): State<AppState>,
    Path((account_id, status_id)): Path<(String, String)>,
    env: RequestEnv,
) -> AppResult<Response> {
    index(
        &state,
        Param::IdString(&account_id),
        &status_id,
        &env,
        Kind::Shares,
    )
    .await
}

async fn index(
    state: &AppState,
    param: Param<'_>,
    status_id: &str,
    env: &RequestEnv,
    kind: Kind,
) -> AppResult<Response> {
    let resolved =
        match base_controller::resolve(state, env, Some(param), &Options::default()).await? {
            Ok(resolved) => resolved,
            Err(response) => return Ok(response),
        };

    let status = match set_status(state, &resolved, status_id).await? {
        Some(status) => status,
        None => return Err(AppError::Status(404)),
    };

    let json = render_collection(state, &status, kind).await?;
    let mut response = base_controller::render(&json);

    let public = status.decision().is_distributable() && resolved.public_fetch_mode();
    base_controller::expires_in(&mut response, 0, public);
    base_controller::vary_by_signature(&mut response, resolved.authorized_fetch_mode);
    Ok(response)
}

pub async fn set_status(
    state: &AppState,
    resolved: &Resolved,
    status_id: &str,
) -> AppResult<Option<StatusRow>> {
    let Ok(status_id) = status_id.parse::<i64>() else {
        return Ok(None);
    };
    let Some(status) = StatusRow::find_by_id(state.reading(), status_id).await? else {
        return Ok(None);
    };
    if status.account_id != resolved.account().id {
        return Ok(None);
    }

    let viewer = resolved.signed_request_account().map(|account| account.id);
    let facts = StatusPolicyFacts::load(state.reading(), status.id, viewer).await?;
    if !facts.show() {
        return Ok(None);
    }

    Ok(Some(status))
}

async fn render_collection(
    state: &AppState,
    status: &StatusRow,
    kind: Kind,
) -> AppResult<serde_json::Value> {
    let author = crate::models::account::find(state.reading(), status.account_id).await?;
    let reference = crate::app::lib::inline_renderer::status_ref(status, &author, None);
    let uris = &state.runtime.renderer.ctx.uris;

    let stats: Option<(i64, i64)> = sqlx::query_as(
        "SELECT favourites_count, reblogs_count FROM status_stats WHERE status_id = $1",
    )
    .bind(status.id)
    .fetch_optional(state.reading())
    .await?;
    let (favourites_count, reblogs_count) = stats.unwrap_or((0, 0));

    let (id, size) = match kind {
        Kind::Likes => (uris.likes_uri_for(&reference).ok(), favourites_count),
        Kind::Shares => (uris.shares_uri_for(&reference).ok(), reblogs_count),
    };

    Ok(ap::render(&ap::collection(&Collection {
        id,
        ordered: false,
        size: Some(size),
        ..Default::default()
    })))
}
