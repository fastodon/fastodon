use axum::extract::{ConnectInfo, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::application_controller::{begin_web, Guards, Web};
use crate::app::controllers::auth::challenges_controller::{account_header, OwnedAccountHeader};
use crate::app::views::page::{self, ModalPage, Request as PageRequest, UserChrome};
use crate::app::views::shares::show;
use crate::error::AppResult;
use crate::AppState;

pub const ENTRYPOINT: &str = "share.tsx";

pub fn routes() -> Router<AppState> {
    Router::new().route("/share", get(show_action))
}

pub async fn show_action(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
) -> Response {
    let mut web = match begin_web(
        &state,
        peer.map(|Extension(ConnectInfo(peer))| peer),
        &headers,
        Guards::default(),
    )
    .await
    {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };

    if web.current.is_none() {
        let path = web.routes.new_user_session_path();
        return web.redirect_to(&path);
    }

    match render(&state, &mut web).await {
        Ok(rendered) => web.finish(rendered.into_response()),
        Err(error) => web.halt(error),
    }
}

async fn render(state: &AppState, web: &mut Web) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let user = match web.current.as_ref() {
        Some(current) => Some(UserChrome::load(state.reading(), current.user.id).await?),
        None => None,
    };
    let token = web.csrf_token();
    let hosts = state.hosts();

    let body = show::render(&locale);
    let mascot = page::mascot_url(state).await?;
    let owned = match web.current.as_ref() {
        Some(current) => Some(account_header(state, current.user.account_id, &web.routes).await?),
        None => None,
    };
    let header = owned.as_ref().map(OwnedAccountHeader::borrow);

    page::render_modal(
        state,
        &PageRequest {
            locale: &locale,
            user: user.as_ref(),
            csrf_token: Some(&token),
            skip_csrf_meta_tags: false,
            force_color_scheme: None,
            html_classes: None,
            host: &hosts.web_domain,
            web_app: false,
            admin: false,
        },
        &ModalPage {
            page_title: None,
            body: &body,
            account_header: header.as_ref(),
            mascot_url: &mascot,
        },
    )
    .await
}
