use axum::extract::{Path, State};
use axum::response::Response;
use axum::routing::get;
use axum::Router;

use crate::app::controllers::activitypub::base_controller::{self, Options};
use crate::app::controllers::concerns::account_owned_concern::Param;
use crate::app::serializers::ap_serializer as ap;
use crate::error::{AppError, AppResult};
use crate::policies::status_policy::StatusPolicyFacts;
use crate::support::action_dispatch::request::RequestEnv;
use crate::AppState;

pub const EXPIRES_IN: i64 = 30;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/users/{account_username}/quote_authorizations/{id}",
            get(show_by_username),
        )
        .route(
            "/ap/users/{account_id}/quote_authorizations/{id}",
            get(show_by_account_id),
        )
}

async fn show_by_username(
    State(state): State<AppState>,
    Path((username, id)): Path<(String, String)>,
    env: RequestEnv,
) -> AppResult<Response> {
    show(&state, Param::Username(&username), &id, &env).await
}

async fn show_by_account_id(
    State(state): State<AppState>,
    Path((account_id, id)): Path<(String, String)>,
    env: RequestEnv,
) -> AppResult<Response> {
    show(&state, Param::IdString(&account_id), &id, &env).await
}

async fn show(
    state: &AppState,
    param: Param<'_>,
    id: &str,
    env: &RequestEnv,
) -> AppResult<Response> {
    let resolved =
        match base_controller::resolve(state, env, Some(param), &Options::default()).await? {
            Ok(resolved) => resolved,
            Err(response) => return Ok(response),
        };

    let Ok(quote_id) = id.parse::<i64>() else {
        return Err(AppError::Status(404));
    };
    let account = resolved.account();

    let Some(quote) = crate::models::quote::Quote::find(state.reading(), quote_id).await? else {
        return Err(AppError::Status(404));
    };
    if quote.quoted_account_id != Some(account.id) || !quote.is_accepted() {
        return Err(AppError::Status(404));
    }

    let Some(quoted_status_id) = quote.quoted_status_id else {
        return Err(AppError::Status(404));
    };
    let Some(quoted_status) =
        crate::models::status::StatusRow::find_by_id(state.reading(), quoted_status_id).await?
    else {
        return Err(AppError::Status(404));
    };
    let Some(status) =
        crate::models::status::StatusRow::find_by_id(state.reading(), quote.status_id).await?
    else {
        return Err(AppError::Status(404));
    };

    let viewer = resolved.signed_request_account().map(|account| account.id);
    let facts = StatusPolicyFacts::load(state.reading(), quoted_status.id, viewer).await?;
    if !facts.show() {
        return Err(AppError::Status(404));
    }

    let author = crate::models::account::find(state.reading(), status.account_id).await?;
    let quoted_author =
        crate::models::account::find(state.reading(), quoted_status.account_id).await?;

    let record = ap::QuoteRecord {
        id: quote.id,
        activity_uri: quote.activity_uri.clone(),
        account: crate::app::lib::inline_renderer::account_ref(&author),
        quoted_account: Some(crate::app::lib::inline_renderer::account_ref(
            &quoted_author,
        )),
        quoted_account_id: quote.quoted_account_id,
        quoted_status: Some(crate::app::lib::inline_renderer::status_ref(
            &quoted_status,
            &quoted_author,
            None,
        )),
        status: crate::app::lib::inline_renderer::status_ref(&status, &author, None),
        allow_post_inlining: false,
        status_note: None,
        approval_uri: quote.approval_uri.clone(),
        approved: quote.is_accepted(),
    };

    let json = ap::render(&ap::quote_authorization(
        &state.runtime.renderer.ctx,
        &record,
        false,
    ));
    let mut response = base_controller::render(&json);

    if quoted_status.decision().is_distributable() && resolved.public_fetch_mode() {
        base_controller::expires_in(&mut response, EXPIRES_IN, true);
    }
    base_controller::vary_by_signature(&mut response, resolved.authorized_fetch_mode);
    Ok(response)
}
