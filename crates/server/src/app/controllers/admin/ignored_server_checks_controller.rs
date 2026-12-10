//! `Admin::IgnoredServerChecksController`: ignore or restore a server check.

use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Extension, Router};

use crate::app::controllers::admin::base_controller::{
    begin_page, current_user, finish_redirect, finish_response, FORBIDDEN,
};
use crate::error::AppError;
use crate::models::admin_server_check::ServerCheck;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route(
        "/admin/ignored_server_checks/{key}",
        post(create).delete(destroy),
    )
}

pub async fn create(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(key): Path<String>,
) -> Response {
    update(state, peer, headers, key, true).await
}

pub async fn destroy(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(key): Path<String>,
) -> Response {
    update(state, peer, headers, key, false).await
}

/// The `:key` of `/ignored_server_checks/:key(.:format)`: a segment cannot hold a dot.
fn route_key(segment: &str) -> Option<&str> {
    match segment.split_once('.') {
        None => Some(segment),
        Some((key, format)) if !key.is_empty() && !format.is_empty() && !format.contains('.') => {
            Some(key)
        }
        Some(_) => None,
    }
}

async fn update(
    state: AppState,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    key: String,
    ignored: bool,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let key = route_key(&key).ok_or(AppError::NotFound)?;
        let mut check = ServerCheck::find_or_initialize_by_key(state.writing(), key).await?;
        // `authorize check, :ignore?` / `:restore?`: `record.authorized?(current_user)`.
        if !check.authorized(&current_user(&web)?.actor()) {
            return Err(AppError::Forbidden(FORBIDDEN.to_owned()));
        }
        check.update_ignored(state.writing(), ignored).await?;
        let path = web.routes.admin_server_checks_path();
        Ok(finish_redirect(&mut web, &path))
    }
    .await;
    finish_response(&mut web, result)
}

#[cfg(test)]
mod tests {
    use super::route_key;

    #[test]
    fn a_format_suffix_is_not_part_of_the_key() {
        assert_eq!(route_key("rules"), Some("rules"));
        assert_eq!(route_key("rules.json"), Some("rules"));
        assert_eq!(route_key("rules.json.html"), None);
        assert_eq!(route_key(".json"), None);
    }
}
