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

pub const CONTROLLER_NAME: &str = "custom_filters";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/settings/exports/custom_filters", get(index))
        .route("/settings/exports/custom_filters.json", get(index))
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
        Format::Json,
        move |exported| async move {
            exported
                .to_custom_filters_json(inner.reading(), &inner.runtime.renderer.ctx.uris)
                .await
        },
    )
    .await
}
