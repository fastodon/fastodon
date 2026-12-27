use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::{Extension, Router};

use crate::app::controllers::application_controller::Guards;
use crate::app::controllers::settings::base_controller::{
    begin_page, finish_redirect, require_not_suspended,
};
use crate::app::views::views_i18n::t;
use crate::error::AppError;
use crate::models::session_activation::SessionActivation;
use crate::AppState;

pub const SESSION_PATH: &str = "/settings/sessions/{id}";

const GUARDS: Guards = Guards::SKIP_FUNCTIONAL;

pub fn routes() -> Router<AppState> {
    Router::new().route(SESSION_PATH, axum::routing::delete(destroy))
}

pub async fn destroy(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let mut web = crate::or_respond!(begin_page(&state, peer, &headers, GUARDS).await);
    let result = async {
        require_not_suspended(&state, &web).await?;
        let id = crate::auth::parse_id(&id)?;
        let current = web.current_user()?.clone();

        let record = match SessionActivation::find(state.reading(), id).await? {
            record if record.user_id == current.user.id => record,
            _ => return Err(AppError::NotFound),
        };

        let mut redis = state.redis.clone();
        record.destroy(state.writing(), &mut redis).await?;

        let locale = web.locale();
        web.flash.set(
            "notice",
            serde_json::Value::String(t(&locale, "sessions.revoke_success").to_owned()),
        );
        let path = web.routes.edit_user_registration_path();
        Ok(finish_redirect(&mut web, &path))
    }
    .await;
    web.respond(result)
}
