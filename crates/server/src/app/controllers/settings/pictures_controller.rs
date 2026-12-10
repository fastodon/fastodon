use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Router};

use crate::app::controllers::application_controller::Guards;
use crate::app::controllers::settings::base_controller::begin_page;
use crate::app::views::views_i18n::t;
use crate::error::AppError;
use crate::models::account::{self, MediaKind};
use crate::AppState;

pub const PICTURE_PATH: &str = "/settings/profile/pictures/{id}";

pub const PROFILE_PATH: &str = "/settings/profile";

pub fn routes() -> Router<AppState> {
    Router::new().route(PICTURE_PATH, axum::routing::delete(destroy))
}

pub async fn destroy(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers, Guards::default()).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let Some(current) = web.current.clone() else {
            return Err(AppError::Internal("missing user".to_owned()));
        };

        let kind = match id.as_str() {
            "avatar" => MediaKind::Avatar,
            "header" => MediaKind::Header,
            _ => return Err(AppError::Status(400)),
        };

        let mut redis = state.redis.clone();
        let mut account = account::find(state.writing(), current.user.account_id).await?;
        let attachment = match kind {
            MediaKind::Avatar => account.avatar_attachment(),
            MediaKind::Header => account.header_attachment(),
        };
        let backend = match state.runtime.storage_backend() {
            Ok(backend) => backend,
            Err(error) => return Err(AppError::Internal(error.to_string())),
        };
        account::clear_media(&mut account, kind);
        match kind {
            MediaKind::Avatar => account.avatar_remote_url = Some(String::new()),
            MediaKind::Header => account.header_remote_url = String::new(),
        }

        let outcome = crate::app::services::update_account_service::call_preassigned(
            state.writing(),
            &mut redis,
            &mut account,
            &account::AccountAttributes::default(),
        )
        .await;

        match outcome {
            Ok(()) => {
                let _ = crate::support::paperclip::write::destroy(
                    &attachment,
                    &state.runtime.renderer.paperclip,
                    &backend,
                )
                .await;
            }
            Err(AppError::Validation(_)) => {
                let mut response = web.redirect_to(PROFILE_PATH);
                *response.status_mut() = axum::http::StatusCode::FOUND;
                return Ok(response);
            }
            Err(error) => return Err(error),
        }

        crate::app::workers::activitypub::update_distribution_worker::enqueue_debounced(
            &mut redis, account.id,
        )
        .await?;

        let locale = web.locale();
        web.flash.set(
            "notice",
            serde_json::Value::String(t(&locale, "generic.changes_saved_msg").to_owned()),
        );
        let mut response = web.redirect_to(PROFILE_PATH);
        *response.status_mut() = axum::http::StatusCode::SEE_OTHER;
        Ok(response)
    }
    .await;
    web.respond(result)
}
