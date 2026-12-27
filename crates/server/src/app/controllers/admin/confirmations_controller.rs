use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::post;
use axum::{Extension, Router};

use crate::app::controllers::admin::base_controller::{
    self, authorize, begin_page, finish_response,
};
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
    let mut web = crate::or_respond!(begin_page(&state, peer, &headers).await);
    let result = async {
        let account_id = crate::auth::parse_id(&account_id)?;
        let target = base_controller::user_for_account(state.writing(), account_id).await?;
        let flash = if action == Action::Resend && target.confirmed {
            (
                "error",
                "admin.accounts.resend_confirmation.already_confirmed",
            )
        } else {
            perform(&state, &web, &target, action).await?;
            ("notice", "admin.accounts.resend_confirmation.success")
        };
        if action == Action::Resend {
            let message = crate::app::views::views_i18n::t(&web.locale(), flash.1);
            web.flash
                .set(flash.0, serde_json::Value::String(message.to_owned()));
        }
        let path = web.routes.admin_accounts_path(None);
        Ok(web.redirect_to(&path))
    }
    .await;
    finish_response(&mut web, result)
}

async fn perform(
    state: &AppState,
    web: &crate::app::controllers::application_controller::Web,
    target: &base_controller::TargetUser,
    action: Action,
) -> AppResult<()> {
    let record = base_controller::user_record(state.writing(), target).await?;
    let current_account_id = authorize(web, |actor| {
        crate::policies::user::confirm(actor, &record.as_record())
    })?;
    let locale = base_controller::current_user(web)?.locale.clone();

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
                locale.as_deref().unwrap_or("en"),
                chrono::Utc::now(),
            )
            .await?
            .map_err(|_| AppError::NotFound)?;
            "resend"
        }
    };

    crate::app::controllers::concerns::accountable_concern::log_action(
        state.writing(),
        current_account_id,
        logged,
        LogTarget::user(target.id, target.account_acct.clone(), target.account_id),
    )
    .await?;

    Ok(())
}
