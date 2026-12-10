use axum::extract::{ConnectInfo, Request, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Extension, Router};

use crate::app::controllers::application_controller::{begin_web, halt, Guards};
use crate::config::routes::with_query;
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route("/auth/acceptance", post(create))
}

pub async fn create(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    request: Request,
) -> Response {
    let params = match Parameters::from_request(request).await {
        Ok(params) => params,
        Err(error) => return halt(&state, error, None),
    };

    let mut web = match begin_web(
        &state,
        peer.map(|Extension(ConnectInfo(peer))| peer),
        &headers,
        Guards::default(),
    )
    .await
    {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };

    let path = with_query(
        &web.routes.new_user_registration_path(),
        &[
            ("accept", params.present_string("accept")),
            ("invite_code", params.present_string("invite_code")),
        ],
    );
    web.redirect_to(&path)
}
