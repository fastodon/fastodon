use axum::extract::{ConnectInfo, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::application_controller::{Guards, Web};
use crate::app::controllers::settings::base_controller::{begin_page, finish_page};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::settings::featured_tags::index as index_view;
use crate::app::views::settings::shared::profile_navigation::{self, ProfileNavigation};
use crate::app::views::settings::shared::profile_new_notice;
use crate::error::AppResult;
use crate::AppState;

pub const FEATURED_TAGS_PATH: &str = "/settings/featured_tags";

pub const PROFILE_PATH: &str = "/settings/profile";

pub const VERIFICATION_PATH: &str = "/settings/verification";

pub const PROFILE_EDIT_PATH: &str = "/profile/edit";

pub fn routes() -> Router<AppState> {
    Router::new().route(FEATURED_TAGS_PATH, get(index))
}

pub async fn index(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers, Guards::default()).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let rendered = render_index(&state, &mut web).await;
    finish_page(&mut web, rendered)
}

pub fn navigation(state: &AppState, locale: &str, current_path: &str) -> String {
    profile_navigation::render(&ProfileNavigation {
        locale,
        current_path,
        profile_path: PROFILE_PATH,
        verification_path: VERIFICATION_PATH,
        featured_tags_path: FEATURED_TAGS_PATH,
        assets: &state.web.assets,
    })
}

pub fn new_notice(state: &AppState, locale: &str) -> String {
    profile_new_notice::render(locale, &state.web.assets, PROFILE_EDIT_PATH)
}

async fn render_index(state: &AppState, web: &mut Web) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let heading = index_view::heading(&locale, &navigation(state, &locale, FEATURED_TAGS_PATH));
    let body = index_view::render(&new_notice(state, &locale));
    let title = index_view::page_title(&locale);

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: Some(&heading),
            heading_actions: None,
            body: &body,
            current_path: FEATURED_TAGS_PATH.to_owned(),
        },
    )
    .await
}
