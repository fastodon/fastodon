use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::redirect::base_controller;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route("/redirect/statuses/{id}", get(show))
}

pub async fn show(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let mut web = crate::or_respond!(base_controller::begin(&state, peer, &headers).await);
    let result = async {
        let id = crate::auth::parse_id(&id)?;
        let status = match crate::models::status::StatusRow::find_by_id(state.reading(), id).await?
        {
            Some(status) => status,
            None => return Err(crate::error::AppError::NotFound),
        };
        let redirect_path = (!status.is_local() && status.is_distributable())
            .then(|| status.url.clone())
            .flatten()
            .filter(|url| !crate::app::helpers::json_ld_helper::unsupported_uri_scheme(Some(url)));
        Ok(base_controller::finish(&state, &mut web, redirect_path).await)
    }
    .await;
    web.respond(result)
}
