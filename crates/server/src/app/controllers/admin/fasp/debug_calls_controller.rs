use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Extension, Router};

use crate::app::controllers::admin::base_controller::{
    authorize, begin_page, finish_redirect, finish_response,
};
use crate::app::controllers::admin::fasp::providers_controller::PROVIDERS_PATH;
use crate::error::AppError;
use crate::models::fasp::capability::Remote;
use crate::models::fasp::provider::Provider;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route(
        "/admin/fasp/providers/{provider_id}/debug_calls",
        post(create),
    )
}

pub async fn create(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(provider_id): Path<String>,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let provider_id = provider_id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let provider = Provider::find(state.reading(), provider_id).await?;
        authorize(&web, crate::policies::fasp_provider::update)?;

        let mut redis = state.redis.clone();
        provider
            .perform_debug_call(&mut Remote {
                pool: state.writing(),
                redis: &mut redis,
                environment: &state.runtime.environment,
                now: chrono::Utc::now(),
            })
            .await?;
        Ok(finish_redirect(&mut web, PROVIDERS_PATH))
    }
    .await;
    finish_response(&mut web, result)
}
