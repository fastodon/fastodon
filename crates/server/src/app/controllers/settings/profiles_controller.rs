use axum::extract::{ConnectInfo, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::application_controller::{Guards, Web};
use crate::app::controllers::settings::base_controller::{begin_page, finish_page};
use crate::app::controllers::settings::featured_tags_controller::{navigation, new_notice};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::settings::profiles::show as show_view;
use crate::error::AppResult;
use crate::AppState;

pub const PROFILE_PATH: &str = "/settings/profile";

pub fn routes() -> Router<AppState> {
    Router::new().route(PROFILE_PATH, get(show))
}

pub async fn show(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers, Guards::default()).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let rendered = render_show(&state, &mut web).await;
    finish_page(&mut web, rendered)
}

async fn render_show(state: &AppState, web: &mut Web) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let heading_navigation = navigation(state, &locale, PROFILE_PATH);
    let body = show_view::render(&new_notice(state, &locale));
    let title = show_view::page_title(&locale);
    let heading = show_view::heading(&locale, &heading_navigation);

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: Some(&heading),
            heading_actions: None,
            body: &body,
            current_path: PROFILE_PATH.to_owned(),
        },
    )
    .await
}
