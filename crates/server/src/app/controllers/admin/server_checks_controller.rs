//! `Admin::ServerChecksController`, and the `/admin/server_health` redirect.

use axum::extract::{ConnectInfo, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::admin::base_controller::{authorize, begin_page, finish_page};
use crate::app::controllers::application_controller::Web;
use crate::app::views::admin::server_checks::index::{self as index_view, Index};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::error::AppResult;
use crate::models::admin_server_check::{Config, Context, ServerCheck};
use crate::policies::Actor;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/admin/server_checks", get(index))
        // `get '/server_health', to: redirect('/admin/server_checks')`
        .route(
            "/admin/server_health",
            get(|| async {
                crate::app::controllers::web_app_controllers::permanent_redirect(
                    "/admin/server_checks",
                )
            }),
        )
}

/// What the server check runners need from the application.
pub struct CheckEnvironment {
    config: Config,
    backend: Result<crate::support::paperclip::storage::Backend, String>,
}

impl CheckEnvironment {
    pub fn resolve(state: &AppState) -> Self {
        Self {
            config: Config::resolve(&state.env, state.request.clone()),
            backend: state
                .runtime
                .storage_backend()
                .map_err(|error| error.to_string()),
        }
    }

    pub fn context<'a>(&'a self, state: &'a AppState) -> Context<'a> {
        Context {
            pool: state.writing(),
            storage: self
                .backend
                .as_ref()
                .map(|store| crate::models::concerns::attachmentable::Storage {
                    options: &state.runtime.renderer.paperclip,
                    store,
                })
                .map_err(Clone::clone),
            binaries: &state.runtime.binaries,
            config: &self.config,
        }
    }
}

/// `Admin::ServerCheck.checks_for(user)`.
pub async fn checks_for(state: &AppState, actor: &Actor<'_>) -> AppResult<Vec<ServerCheck>> {
    let environment = CheckEnvironment::resolve(state);
    ServerCheck::checks_for(&environment.context(state), actor).await
}

pub async fn index(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        authorize(&web, crate::policies::server_check::index)?;
        render_index(&state, &mut web).await
    }
    .await;
    finish_page(&mut web, result)
}

async fn render_index(state: &AppState, web: &mut Web) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let checks = {
        let current = crate::app::controllers::admin::base_controller::current_user(web)?;
        checks_for(state, &current.actor()).await?
    };
    let routes = web.routes.clone();
    let assets = &state.web.assets;
    let material_symbol =
        |icon: &str| crate::app::helpers::application_helper::material_symbol(assets, icon);
    let body = index_view::render(&Index {
        locale: &locale,
        routes: &routes,
        checks: &checks,
        material_symbol: &material_symbol,
    })?;
    let title = index_view::page_title(&locale);
    let heading = index_view::heading(&locale);

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: Some(&heading),
            heading_actions: None,
            body: &body,
            current_path: routes.admin_server_checks_path(),
        },
    )
    .await
}
