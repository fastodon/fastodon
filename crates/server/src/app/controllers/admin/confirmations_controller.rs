use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::post;
use axum::{Extension, Router};

use crate::app::controllers::admin::base_controller::{self, Begin, Session, TargetUser};
use crate::error::{AppError, AppResult};
use crate::models::admin_action_log::LogTarget;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/admin/accounts/{account_id}/confirmation", post(create))
        .route(
            "/admin/accounts/{account_id}/confirmation/resend",
            post(resend),
        )
}

pub async fn create(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    Path(account_id): Path<String>,
    headers: HeaderMap,
) -> Response {
    dispatch(state, peer, account_id, headers, Action::Confirm).await
}

pub async fn resend(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    Path(account_id): Path<String>,
    headers: HeaderMap,
) -> Response {
    dispatch(state, peer, account_id, headers, Action::Resend).await
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Confirm,
    Resend,
}

async fn dispatch(
    state: AppState,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    account_id: String,
    headers: HeaderMap,
    action: Action,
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
    let target = match base_controller::user_for_account(state.writing(), account_id).await {
        Ok(target) => target,
        Err(error) => return base_controller::error_response(&state, error, cookie),
    };

    if action == Action::Resend && target.confirmed {
        return base_controller::redirect_to(&session.routes.admin_accounts_path(None), cookie);
    }

    match perform(&state, &session, &target, action).await {
        Ok(()) => base_controller::redirect_to(&session.routes.admin_accounts_path(None), cookie),
        Err(error) => base_controller::error_response(&state, error, cookie),
    }
}

async fn perform(
    state: &AppState,
    session: &Session,
    target: &TargetUser,
    action: Action,
) -> AppResult<()> {
    let record = base_controller::user_record(state.writing(), target).await?;
    if !crate::policies::user::confirm(&session.current.actor(), &record.as_record()) {
        return Err(AppError::NotPermitted);
    }

    let mut redis = state.redis.clone();
    let mut user = crate::models::user::PersistedUser::find(state.writing(), target.id).await?;

    let logged = match action {
        Action::Confirm => {
            let registrations_mode = state
                .runtime
                .settings
                .read_string(state.writing(), &mut redis, "registrations_mode")
                .await?;
            user.mark_email_as_confirmed(
                state.writing(),
                &mut redis,
                &registrations_mode,
                state.rails_env().is_local(),
                chrono::Utc::now(),
            )
            .await?;
            "confirm"
        }
        Action::Resend => {
            crate::models::concerns::user::confirmation::resend_confirmation_instructions(
                state.writing(),
                &mut redis,
                user.id,
                session.current.locale.as_deref().unwrap_or("en"),
                chrono::Utc::now(),
            )
            .await?
            .map_err(|_| AppError::NotFound)?;
            "resend"
        }
    };

    crate::app::controllers::concerns::accountable_concern::log_action(
        state.writing(),
        session.current.user.account_id,
        logged,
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
