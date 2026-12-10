use axum::extract::{ConnectInfo, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::get;
use axum::Extension;
use axum::Router;

use crate::app::controllers::concerns::settings::export_controller_concern::{
    index as export, Format,
};
use crate::AppState;

pub const CONTROLLER_NAME: &str = "lists";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/settings/exports/lists", get(index))
        .route("/settings/exports/lists.csv", get(index))
}

pub async fn index(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    env: crate::support::action_dispatch::request::RequestEnv,
) -> Response {
    let inner = state.clone();
    export(
        &state,
        peer.map(|Extension(ConnectInfo(peer))| peer),
        &headers,
        &env,
        CONTROLLER_NAME,
        Format::Csv,
        move |exported| async move { exported.to_lists_csv(inner.reading()).await },
    )
    .await
}
