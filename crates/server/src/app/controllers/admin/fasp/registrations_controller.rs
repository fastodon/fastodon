use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Router};

use crate::app::controllers::admin::base_controller::{
    authorize, begin_page, finish_page, finish_redirect, finish_response,
};
use crate::app::controllers::admin::fasp::providers_controller::{
    edit_provider_path, provider_path, PROVIDERS_PATH,
};
use crate::app::controllers::application_controller::Web;
use crate::app::views::admin::fasp::registrations::new as new_view;
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::error::{AppError, AppResult};
use crate::models::fasp::capability::Remote;
use crate::models::fasp::provider::Provider;
use crate::AppState;

pub fn registration_path(id: i64) -> String {
    format!("/admin/fasp/providers/{id}/registration")
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/admin/fasp/providers/{provider_id}/registration/new",
            get(new),
        )
        .route(
            "/admin/fasp/providers/{provider_id}/registration",
            post(create),
        )
}

pub async fn new(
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
        authorize(&web, crate::policies::fasp_provider::create)?;
        render_new(&state, &mut web, &provider).await
    }
    .await;
    finish_page(&mut web, result)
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
        authorize(&web, crate::policies::fasp_provider::create)?;

        let mut redis = state.redis.clone();
        provider
            .update_info(
                &mut Remote {
                    pool: state.writing(),
                    redis: &mut redis,
                    environment: &state.runtime.environment,
                    now: chrono::Utc::now(),
                },
                true,
            )
            .await?;
        Ok(finish_redirect(&mut web, &edit_provider_path(provider_id)))
    }
    .await;
    finish_response(&mut web, result)
}

async fn render_new(
    state: &AppState,
    web: &mut Web,
    provider: &Provider,
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let token = web.csrf_token();
    let url = registration_path(provider.id);
    let reject = provider_path(provider.id);
    let fingerprint = provider
        .provider_public_key_fingerprint()
        .unwrap_or_default();

    let body = new_view::render(&new_view::New {
        locale: &locale,
        url: &url,
        reject_path: &reject,
        authenticity_token: Some(&token),
        name: &provider.name,
        fingerprint: &fingerprint,
    });
    let title = new_view::page_title(&locale);

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: None,
            body: &body,
            current_path: PROVIDERS_PATH.to_owned(),
        },
    )
    .await
}
