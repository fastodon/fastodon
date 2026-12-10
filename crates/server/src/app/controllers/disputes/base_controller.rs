use axum::extract::ConnectInfo;
use axum::http::HeaderMap;
use axum::Extension;

use crate::app::controllers::application_controller::{begin_web, Guards, Web};
pub use crate::app::controllers::settings::base_controller::{finish_html, finish_page};
use crate::AppState;

pub async fn begin(
    state: &AppState,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: &HeaderMap,
) -> Result<Web, crate::app::controllers::application_controller::Halted> {
    let mut web = begin_web(
        state,
        peer.map(|Extension(ConnectInfo(peer))| peer),
        headers,
        Guards {
            check_self_destruct: true,
            require_functional: false,
            update_user_sign_in: true,
            store_referrer: false,
        },
    )
    .await?;

    if web.current.is_none() {
        let path = web.routes.new_user_session_path();
        return Err(web.redirect_to(&path).into());
    }

    Ok(web)
}
