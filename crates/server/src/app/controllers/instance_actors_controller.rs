use axum::extract::{ConnectInfo, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::activitypub::base_controller;
use crate::app::serializers::ap_serializer as ap;
use crate::error::AppResult;
use crate::AppState;

pub const EXPIRES_IN: i64 = 10 * 60;

pub const RESTRICT_FIELDS_TO: [&str; 9] = [
    "id",
    "type",
    "preferred_username",
    "inbox",
    "outbox",
    "public_key",
    "endpoints",
    "url",
    "manually_approves_followers",
];

pub fn routes() -> Router<AppState> {
    Router::new().route("/actor", get(show))
}

async fn show(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
) -> AppResult<Response> {
    if state.runtime.self_destruct {
        if let Err(response) = crate::app::controllers::application_controller::begin_optional_json(
            &state,
            peer.map(|Extension(ConnectInfo(peer))| peer),
            &headers,
            crate::app::controllers::application_controller::Guards {
                check_self_destruct: true,
                require_functional: false,
                update_user_sign_in: false,
                store_referrer: false,
            },
        )
        .await
        {
            return Ok(response.into_response());
        }
    }
    let account = crate::models::account::representative(state.writing()).await?;
    let mut redis = state.redis.clone();
    let renderer = &state.runtime.renderer;

    let facts = crate::app::serializers::ap_hydrate::actor(
        state.reading(),
        &mut redis,
        renderer,
        &account,
        &renderer.tag_manager.local_domain,
    )
    .await?;

    let json = ap::render_with_fields(&ap::actor(&renderer.ctx, &facts), Some(&RESTRICT_FIELDS_TO));

    let mut response = base_controller::render(&json);
    base_controller::expires_in(&mut response, EXPIRES_IN, true);
    base_controller::vary_by_signature(&mut response, false);
    Ok(response)
}
