use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::redirect::base_controller;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route("/redirect/collections/{id}", get(show))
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
        let collection = crate::models::collection::Collection::find(state.reading(), id).await?;
        let suspended = crate::models::account::find_by_id(state.reading(), collection.account_id)
            .await?
            .is_none_or(|account| account.suspended_at.is_some());

        let redirect_path = (!collection.local && !suspended)
            .then(|| collection.url.clone())
            .flatten()
            .filter(|url| !crate::app::helpers::json_ld_helper::unsupported_uri_scheme(Some(url)));
        Ok(base_controller::finish(&state, &mut web, redirect_path).await)
    }
    .await;
    web.respond(result)
}
