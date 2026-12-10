use axum::extract::{Path, Request, State};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::json;

use crate::error::{AppError, AppResult};
use crate::models::account::AccountRow;
use crate::models::user_role::Privilege;
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route(
        "/api/v1/accounts/{account_id}/email_subscriptions",
        post(create),
    )
}

pub async fn create(
    State(state): State<AppState>,
    Path(account_id): Path<String>,
    request: Request,
) -> AppResult<Response> {
    let account_id = crate::auth::parse_id(&account_id)?;
    let account = set_account(&state, account_id).await?;
    require_feature_enabled(&state).await?;
    require_account_permissions(&state, &account).await?;

    let params = Parameters::from_request(request).await?;
    let email = params.string("email").unwrap_or_default();
    let locale = crate::app::controllers::concerns::localized::current_locale(&state.env);

    let mut redis = state.redis.clone();
    match crate::models::email_subscription::EmailSubscription::create(
        state.writing(),
        &mut redis,
        account.id,
        &email,
        &locale,
        crate::config::env::is_true(&state.env, "EMAIL_DOMAIN_LISTS_APPLY_AFTER_CONFIRMATION"),
        &crate::config::email_domains_lists::allowlist(&state.env),
    )
    .await
    {
        Ok(_) => Ok(Json(json!({})).into_response()),
        Err(AppError::RecordInvalid(error)) => Ok((
            axum::http::StatusCode::UNPROCESSABLE_ENTITY,
            Json(error.as_json(&locale)),
        )
            .into_response()),
        Err(other) => Err(other),
    }
}

async fn set_account(state: &AppState, account_id: i64) -> AppResult<AccountRow> {
    crate::models::account::find_by_id(state.reading(), account_id)
        .await?
        .filter(AccountRow::is_local)
        .ok_or(AppError::NotFound)
}

async fn require_feature_enabled(state: &AppState) -> AppResult<()> {
    let mut redis = state.redis.clone();
    let configured = crate::config::email_subscriptions::enabled(&state.env);
    let setting = state
        .runtime
        .settings
        .read_bool(state.reading(), &mut redis, "email_subscriptions")
        .await?;
    if configured && setting {
        Ok(())
    } else {
        Err(AppError::Status(404))
    }
}

async fn require_account_permissions(state: &AppState, account: &AccountRow) -> AppResult<()> {
    if account.decision(false).is_unavailable() {
        return Err(AppError::Status(404));
    }

    let Some(user_id) = crate::models::user::id_for_account(state.reading(), account.id).await?
    else {
        return Err(AppError::Status(404));
    };

    let user = crate::models::user::PersistedUser::find(state.reading(), user_id).await?;
    let role = user.role(state.reading()).await?;
    let everyone = crate::models::user_role::UserRoleRow::everyone(state.reading()).await?;
    if !role
        .as_role()
        .has(Privilege::ManageEmailSubscriptions, everyone.permissions)
    {
        return Err(AppError::Status(404));
    }

    let locale = crate::app::controllers::concerns::localized::current_locale(&state.env);
    let enabled = user
        .settings(state.reading(), &locale)
        .await
        .map_err(|error| AppError::Internal(error.to_string()))?
        .email_subscriptions_enabled();
    if enabled {
        Ok(())
    } else {
        Err(AppError::Status(404))
    }
}
