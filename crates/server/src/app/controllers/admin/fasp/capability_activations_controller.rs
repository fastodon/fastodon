//! `Admin::Fasp::CapabilityActivationsController`: enables or disables one of a provider's
//! capabilities, telling the provider.

use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Extension, Router};
use serde_json::Value;

use crate::app::controllers::admin::base_controller::{
    authorize, begin_page, finish_redirect, finish_response,
};
use crate::app::controllers::admin::fasp::providers_controller::edit_provider_path;
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::models::fasp::capability::{Capability, Remote};
use crate::models::fasp::provider::Provider;
use crate::AppState;

pub fn capability_activation_path(capability_id: i64) -> String {
    format!("/admin/fasp/capabilities/{capability_id}/activation")
}

pub fn routes() -> Router<AppState> {
    Router::new().route(
        "/admin/fasp/capabilities/{capability_id}/activation",
        post(create).delete(destroy),
    )
}

pub async fn create(
    state: State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    capability_id: Path<String>,
) -> Response {
    toggle(state, peer, headers, capability_id, true).await
}

pub async fn destroy(
    state: State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    capability_id: Path<String>,
) -> Response {
    toggle(state, peer, headers, capability_id, false).await
}

/// `#create` and `#destroy`: `@capability.update!(enabled:)`, then back to the provider.
async fn toggle(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(capability_id): Path<String>,
    enabled: bool,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        // `before_action :set_capability_and_provider` runs before `authorize`.
        let (capability, provider) = set_capability_and_provider(&state, &capability_id).await?;
        authorize(&web, crate::policies::fasp_provider::update)?;

        let mut redis = state.redis.clone();
        let mut remote = Remote {
            pool: state.writing(),
            redis: &mut redis,
            environment: &state.runtime.environment,
            now: chrono::Utc::now(),
        };
        capability
            .update_enabled(state.writing(), &mut remote, &provider, enabled)
            .await?;

        let key = if enabled {
            "admin.fasp.capabilities.activation_msg"
        } else {
            "admin.fasp.capabilities.deactivation_msg"
        };
        let notice = t(&web.locale(), key).to_owned();
        web.flash.set("notice", Value::String(notice));
        Ok(finish_redirect(&mut web, &edit_provider_path(provider.id)))
    }
    .await;
    finish_response(&mut web, result)
}

/// `Fasp::Capability.includes(:fasp_provider).find(params[:capability_id])`.
async fn set_capability_and_provider(
    state: &AppState,
    capability_id: &str,
) -> AppResult<(Capability, Provider)> {
    let id =
        crate::vendor::active_model::id_lookup_value(capability_id).ok_or(AppError::NotFound)?;
    let capability = Capability::find(state.reading(), id).await?;
    let provider = Provider::find(state.reading(), capability.fasp_provider_id).await?;
    Ok((capability, provider))
}
