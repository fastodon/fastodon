use axum::extract::{RawQuery, State};
use axum::http::header::CONTENT_TYPE;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;

use crate::app::controllers::concerns::api::pagination;
use crate::app::lib::webfinger_resource::{self, Resolution};
use crate::error::AppResult;
use crate::models::account::AccountRow;
use crate::vendor::action_controller;
use crate::AppState;

pub const CONTENT_TYPE_VALUE: &str = "application/jrd+json";

pub const EXPIRES_IN: i64 = 3 * 24 * 60 * 60;

pub const FAILURE_EXPIRES_IN: i64 = 3 * 60;

pub fn routes() -> Router<AppState> {
    Router::new().route("/.well-known/webfinger", get(show))
}

fn head_with_expiry(status: StatusCode) -> Response {
    let mut response = status.into_response();
    action_controller::expires_in(&mut response, FAILURE_EXPIRES_IN, true);
    response
}

pub fn config(state: &AppState) -> webfinger_resource::Config {
    let tag_manager = &state.runtime.renderer.tag_manager;
    webfinger_resource::Config {
        local_domain: tag_manager.local_domain.clone(),
        web_domain: tag_manager.web_domain.clone(),
        alternate_domains: state.hosts().alternate_domains,
    }
}

async fn show(State(state): State<AppState>, RawQuery(raw): RawQuery) -> AppResult<Response> {
    let resource = pagination::query_param(raw.as_deref(), "resource");

    let Some(resource) = resource else {
        return Ok(head_with_expiry(StatusCode::BAD_REQUEST));
    };

    let account = match resolve(&state, &resource).await? {
        Ok(account) => account,
        Err(status) => return Ok(head_with_expiry(status)),
    };

    // `permanently_unavailable?`: `unavailable? && deletion_request.nil?`.
    if account.decision(false).is_unavailable()
        && !crate::app::lib::inline_renderer::has_deletion_request(state.reading(), account.id)
            .await?
    {
        return Ok(head_with_expiry(StatusCode::GONE));
    }

    let document = crate::app::serializers::webfinger_serializer::Webfinger::from_account(
        &state.runtime.renderer,
        &account,
        crate::config::env::is_true(&state.env, "DISALLOW_UNAUTHENTICATED_API_ACCESS"),
        state.runtime.config.limited_federation_mode,
    );

    let mut response = (
        [(CONTENT_TYPE, CONTENT_TYPE_VALUE)],
        crate::vendor::active_support_json::encode(&document.as_json()),
    )
        .into_response();
    action_controller::expires_in(&mut response, EXPIRES_IN, true);
    Ok(response)
}

async fn resolve(state: &AppState, resource: &str) -> AppResult<Result<AccountRow, StatusCode>> {
    Ok(
        match webfinger_resource::account(resource, &config(state)) {
            Resolution::Representative => {
                Ok(crate::models::account::representative(state.writing()).await?)
            }
            Resolution::FindLocalById(id) => {
                match crate::models::account::find_by_id(state.reading(), id).await? {
                    Some(account) if account.is_local() => Ok(account),
                    _ => Err(StatusCode::NOT_FOUND),
                }
            }
            Resolution::FindLocal(username) => match username {
                Some(username) => {
                    match crate::models::account::find_local(state.reading(), &username).await? {
                        Some(account) => Ok(account),
                        None => Err(StatusCode::NOT_FOUND),
                    }
                }
                None => Err(StatusCode::NOT_FOUND),
            },
            Resolution::RecordNotFound => Err(StatusCode::NOT_FOUND),
            Resolution::InvalidRequest => Err(StatusCode::BAD_REQUEST),
        },
    )
}
