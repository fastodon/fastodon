use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::settings::base_controller::{begin, halt, redirect_to, Begin, Guards};
use crate::app::helpers::routing_helper::{expiring_asset_url, MediaConfig};
use crate::error::AppError;
use crate::models::backup::Backup;
use crate::AppState;

pub const BACKUP_LINK_TIMEOUT: i64 = 3_600;

pub fn routes() -> Router<AppState> {
    Router::new().route("/backups/{id}/download", get(download))
}

pub async fn download(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let session = match begin(
        &state,
        peer.map(|Extension(ConnectInfo(peer))| peer),
        &headers,
        Guards::SKIP_SELF_DESTRUCT_AND_FUNCTIONAL,
    )
    .await
    {
        Begin::Ready(session) => session,
        Begin::Halt(response) => return response,
    };
    let id = match id.parse::<i64>() {
        Ok(id) => id,
        Err(_) => return halt(&state, AppError::NotFound, Some(&session.cookie)),
    };

    let backup = match Backup::find(state.reading(), id).await {
        Ok(backup) if backup.user_id == Some(session.current.user.id) => backup,
        Ok(_) => return halt(&state, AppError::NotFound, Some(&session.cookie)),
        Err(error) => return halt(&state, error, Some(&session.cookie)),
    };

    let backend = match state.runtime.storage_backend() {
        Ok(backend) => backend,
        Err(error) => {
            return halt(
                &state,
                AppError::Internal(format!("{error:?}")),
                Some(&session.cookie),
            );
        }
    };

    let renderer = &state.runtime.renderer;
    let url = expiring_asset_url(
        &backup.dump_attachment(),
        None,
        BACKUP_LINK_TIMEOUT,
        &MediaConfig {
            options: &renderer.paperclip,
            backend: &backend,
            swift_temp_url_key: match &state.runtime.paperclip_client {
                crate::config::paperclip::Client::Swift(swift) => swift.temp_url_key.as_deref(),
                _ => None,
            },
            assets: &renderer.ctx.assets,
            routes: &renderer.ctx.routes,
        },
    );

    match url {
        Ok(url) => redirect_to(&url, Some(&session.cookie)),
        Err(error) => halt(
            &state,
            AppError::Internal(format!("{error:?}")),
            Some(&session.cookie),
        ),
    }
}
