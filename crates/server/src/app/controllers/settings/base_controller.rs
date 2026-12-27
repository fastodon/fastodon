pub use crate::app::controllers::application_controller::{
    apply_response_headers, begin, finish, halt, redirect_to, Begin, Guards, Session, CACHE_CONTROL,
};

use axum::extract::ConnectInfo;
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::Extension;

use crate::app::controllers::application_controller::{begin_web, Web};
use crate::AppState;

pub async fn begin_page(
    state: &AppState,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: &HeaderMap,
    guards: Guards,
) -> Result<Web, crate::app::controllers::application_controller::Halted> {
    let mut web = begin_web(
        state,
        peer.map(|Extension(ConnectInfo(peer))| peer),
        headers,
        guards,
    )
    .await?;

    if web.current.is_none() {
        let path = web.routes.new_user_session_path();
        return Err(web.redirect_to(&path).into());
    }

    Ok(web)
}

/// [`begin_page`] for pages an account that isn't functional yet may open.
pub async fn begin_unfunctional(
    state: &AppState,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: &HeaderMap,
) -> Result<Web, crate::app::controllers::application_controller::Halted> {
    begin_page(state, peer, headers, Guards::SKIP_FUNCTIONAL).await
}

pub fn finish_html(web: &mut Web, rendered: crate::app::views::page::Rendered) -> Response {
    web.finish(rendered.into_response())
}

pub fn finish_page(
    web: &mut crate::app::controllers::application_controller::Web,
    result: crate::error::AppResult<crate::app::views::page::Rendered>,
) -> axum::response::Response {
    match result {
        Ok(rendered) => finish_html(web, rendered),
        Err(error) => finish_error(web, error),
    }
}

pub fn finish_redirect(web: &mut Web, path: &str) -> Response {
    web.redirect_to(path)
}

pub fn finish_error(web: &mut Web, error: crate::error::AppError) -> Response {
    web.halt(error)
}

pub async fn require_not_suspended(state: &AppState, web: &Web) -> crate::error::AppResult<()> {
    let current = web.current_user()?;
    let suspended: bool =
        sqlx::query_scalar("SELECT suspended_at IS NOT NULL FROM accounts WHERE id = $1")
            .bind(current.user.account_id)
            .fetch_one(state.reading())
            .await?;
    if suspended && current.user.account_id != crate::models::account::INSTANCE_ACTOR_ID {
        return Err(crate::error::AppError::Status(403));
    }
    Ok(())
}
