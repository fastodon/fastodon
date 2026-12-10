//! `RemoteAccountsController`: the `account_with_domain` route (`/@:username_with_domain/(*any)`).
//! It is the home page, answered with a 404 when the path names no remote account or status the
//! permalink redirector could send the visitor to (`require_resource_exists!`).

use axum::extract::{ConnectInfo, OriginalUri, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Extension;

use crate::app::controllers::web_app_controllers;
use crate::AppState;

pub async fn index(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    uri: OriginalUri,
) -> Response {
    let fullpath = uri
        .path_and_query()
        .map(|value| value.as_str().to_owned())
        .unwrap_or_else(|| uri.path().to_owned());
    let mut response = web_app_controllers::home(State(state.clone()), peer, headers, uri).await;
    // The inherited before actions (permalink redirects, the functional and terms checks) run
    // first; `require_resource_exists!` only changes the status of the page they let through.
    if response.status() != StatusCode::OK {
        return response;
    }
    match resource_exists(&state, &fullpath).await {
        Ok(true) => {}
        Ok(false) => *response.status_mut() = StatusCode::NOT_FOUND,
        Err(error) => return error.into_response(),
    }
    response
}

/// `permalink_redirector.object` is present.
async fn resource_exists(state: &AppState, fullpath: &str) -> crate::error::AppResult<bool> {
    let hosts = state.hosts();
    let routes = crate::config::Routes::from_hosts(&hosts);
    let records = crate::app::lib::permalink_redirector::PgRecords {
        pool: state.reading(),
        tag_manager: &state.runtime.renderer.tag_manager,
        routes: &routes,
    };
    let Some(redirector) =
        crate::app::lib::permalink_redirector::PermalinkRedirector::new(fullpath, &records)
    else {
        return Ok(false);
    };
    Ok(redirector.object().await?.is_some())
}
