//! `Admin::Users::SignInTokenAuthenticationsController`: a moderator spares a long-inactive user
//! the e-mailed security code for a while, or restores it.

use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::post;
use axum::{Extension, Router};

use crate::app::controllers::admin::base_controller::authorize;
use crate::app::controllers::admin::base_controller::{
    begin_page, finish_response, user_by_id, user_record,
};
use crate::app::controllers::concerns::accountable_concern::log_action;
use crate::models::admin_action_log::LogTarget;
use crate::models::concerns::user::sign_in_token;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route(
        "/admin/users/{user_id}/sign_in_token_authentication",
        post(create).delete(destroy),
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Change {
    Enable,
    Disable,
}

pub async fn create(
    state: State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    path: Path<String>,
) -> Response {
    change(state, peer, headers, path, Change::Enable).await
}

pub async fn destroy(
    state: State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    path: Path<String>,
) -> Response {
    change(state, peer, headers, path, Change::Disable).await
}

async fn change(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(user_id): Path<String>,
    change: Change,
) -> Response {
    let mut web = crate::or_respond!(begin_page(&state, peer, &headers).await);
    let result = async {
        let user_id = crate::auth::parse_id(&user_id)?;
        let target = user_by_id(state.reading(), user_id).await?;
        let record = user_record(state.reading(), &target).await?;
        let account_id = authorize(&web, |actor| match change {
            Change::Enable => {
                crate::policies::user::enable_sign_in_token(actor, &record.as_record())
            }
            Change::Disable => {
                crate::policies::user::disable_sign_in_token(actor, &record.as_record())
            }
        })?;

        let mut redis = state.redis.clone();
        let action = match change {
            Change::Enable => {
                sign_in_token::enable(&mut redis, user_id).await?;
                "enable_sign_in_token"
            }
            Change::Disable => {
                sign_in_token::disable(state.writing(), &mut redis, user_id).await?;
                "disable_sign_in_token"
            }
        };

        log_action(
            state.writing(),
            account_id,
            action,
            LogTarget::user(user_id, target.account_acct.clone(), target.account_id),
        )
        .await?;

        Ok(web.redirect_to(&crate::config::Routes::admin_account_path(
            target.account_id,
        )))
    }
    .await;
    finish_response(&mut web, result)
}
