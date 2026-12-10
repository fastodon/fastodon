use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::post;
use axum::{Extension, Router};

use crate::app::controllers::admin::base_controller::{self, Begin};
use crate::error::AppError;
use crate::models::admin_action_log::LogTarget;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route("/admin/accounts/{account_id}/reset", post(create))
}

pub async fn create(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    Path(account_id): Path<String>,
    headers: HeaderMap,
) -> Response {
    let session = match base_controller::begin(
        &state,
        peer.as_ref().map(|Extension(ConnectInfo(peer))| *peer),
        &headers,
    )
    .await
    {
        Begin::Ready(session) => session,
        Begin::Halt(response) => return response,
    };

    let account_id = match account_id.parse::<i64>() {
        Ok(account_id) => account_id,
        Err(_) => {
            return base_controller::error_response(
                &state,
                AppError::NotFound,
                Some(session.cookie.as_str()),
            );
        }
    };

    let cookie = Some(session.cookie.as_str());
    match perform(&state, &session, account_id).await {
        Ok(()) => base_controller::redirect_to(
            &crate::config::Routes::admin_account_path(account_id),
            cookie,
        ),
        Err(error) => base_controller::error_response(&state, error, cookie),
    }
}

async fn perform(
    state: &AppState,
    session: &base_controller::Session,
    account_id: i64,
) -> crate::error::AppResult<()> {
    let target = base_controller::user_for_account(state.writing(), account_id).await?;
    let record = base_controller::user_record(state.writing(), &target).await?;

    if !crate::policies::user::reset_password(&session.current.actor(), &record.as_record()) {
        return Err(crate::error::AppError::NotPermitted);
    }

    let mut user = crate::models::user::PersistedUser::find(state.writing(), target.id).await?;
    let mut redis = state.redis.clone();
    let secret = crate::config::env::presence(&state.env, "SECRET_KEY_BASE")
        .ok_or_else(|| crate::error::AppError::Internal("missing secret".to_owned()))?;
    user.reset_password_and_notify(
        state.writing(),
        &mut redis,
        secret,
        None,
        crate::vendor::devise::stretches(state.rails_env()),
        chrono::Utc::now().naive_utc(),
    )
    .await?;

    crate::app::controllers::concerns::accountable_concern::log_action(
        state.writing(),
        session.current.user.account_id,
        "reset_password",
        LogTarget {
            target_type: Some("User".to_owned()),
            target_id: Some(target.id),
            human_identifier: Some(target.account_acct.clone()),
            route_param: Some(target.account_id.to_string()),
            permalink: None,
        },
    )
    .await?;

    Ok(())
}
