use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::delete;
use axum::{Extension, Router};

use crate::app::controllers::admin::base_controller::authorize;
use crate::app::controllers::admin::base_controller::{
    begin_page, finish_redirect, finish_response, user_by_id, user_record,
};
use crate::app::controllers::concerns::accountable_concern::log_action;
use crate::error::AppError;
use crate::models::admin_action_log::LogTarget;
use crate::models::user::PersistedUser;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route(
        "/admin/users/{user_id}/two_factor_authentication",
        delete(destroy),
    )
}

pub async fn destroy(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(user_id): Path<String>,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let user_id = user_id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let target = user_by_id(state.reading(), user_id).await?;
        let record = user_record(state.reading(), &target).await?;
        let account_id = authorize(&web, |actor| {
            crate::policies::user::disable_2fa(actor, &record.as_record())
        })?;

        let user = PersistedUser::find(state.writing(), user_id).await?;
        user.disable_two_factor(state.writing()).await?;

        log_action(
            state.writing(),
            account_id,
            "disable_2fa",
            LogTarget {
                target_type: Some("User".to_owned()),
                target_id: Some(user_id),
                human_identifier: Some(target.account_acct.clone()),
                route_param: Some(target.account_id.to_string()),
                permalink: None,
            },
        )
        .await?;

        let locale = web.locale();
        let mut redis = state.redis.clone();
        crate::app::workers::user_mail_delivery::enqueue(
            &mut redis,
            user_id,
            crate::app::workers::user_mail_delivery::Action::TwoFactorDisabled,
            &locale,
            None,
        )
        .await?;
        Ok(finish_redirect(
            &mut web,
            &crate::config::Routes::admin_account_path(target.account_id),
        ))
    }
    .await;
    finish_response(&mut web, result)
}
