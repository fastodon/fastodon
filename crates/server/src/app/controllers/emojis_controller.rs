use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::activitypub::base_controller;
use crate::app::controllers::application_controller::{self, Guards};
use crate::app::controllers::concerns::cache_concern;
use crate::app::serializers::ap_serializer as ap;
use crate::error::AppError;
use crate::AppState;

pub const EXPIRES_IN: i64 = 3 * 60;

pub fn routes() -> Router<AppState> {
    Router::new().route("/emojis/{id}", get(show))
}

async fn show(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let session = match application_controller::begin_optional_json(
        &state,
        peer.map(|Extension(ConnectInfo(peer))| peer),
        &headers,
        Guards::default(),
    )
    .await
    {
        Ok(session) => session,
        Err(response) => return response.into_response(),
    };
    let response = render(&state, &id)
        .await
        .unwrap_or_else(IntoResponse::into_response);
    application_controller::finish(response, session.cookie.as_deref())
}

async fn render(state: &AppState, id: &str) -> crate::error::AppResult<Response> {
    let id = crate::app::controllers::api::base_controller::parse_id(id)?;
    let record = crate::models::custom_emoji::CustomEmojiRow::find(state.reading(), id).await?;
    if record.domain.is_some() {
        return Err(AppError::NotFound);
    }

    let renderer = &state.runtime.renderer;
    let facts = crate::app::serializers::ap_hydrate::emoji_facts(renderer, &record);
    let json = ap::render(&ap::emoji(&renderer.ctx, &facts));
    let key = format!("emojis/show:custom_emojis/{}", record.id);

    let mut redis = state.redis.clone();
    let body = cache_concern::render_with_cache(&mut redis, &key, EXPIRES_IN, || async {
        Ok(crate::vendor::active_support_json::encode(&json))
    })
    .await?;

    let mut response = base_controller::render_body(body);
    base_controller::expires_in(&mut response, EXPIRES_IN, true);
    base_controller::vary_by_signature(&mut response, state.authorized_fetch_mode().await?);
    Ok(response)
}
