use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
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

const GUARDS: Guards = Guards {
    check_self_destruct: true,
    require_functional: false,
    update_user_sign_in: true,
    store_referrer: false,
};

pub fn routes() -> Router<AppState> {
    Router::new().route(SESSION_PATH, axum::routing::delete(destroy))
}

pub async fn destroy(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers, GUARDS).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        require_not_suspended(&state, &web).await?;
        let id = id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let Some(current) = web.current.clone() else {
            return Err(AppError::Internal("missing user".to_owned()));
        };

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
