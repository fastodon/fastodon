use axum::http::StatusCode;
use axum::response::Response;

use crate::error::{AppError, AppResult};
use crate::models::account::AccountRow;
use crate::vendor::action_controller;
use crate::AppState;

/// The route's path parameters, for `params[:account_username]` or `params[:account_id]`
/// (an account's routes exist under both).
pub struct AccountPath(std::collections::HashMap<String, String>);

impl AccountPath {
    /// `params[:account_username]` when the route has it, else `params[:account_id]`.
    pub fn account(&self) -> Param<'_> {
        match self.0.get("account_username") {
            Some(username) => Param::Username(username),
            None => Param::IdString(self.get("account_id")),
        }
    }

    pub fn get(&self, name: &str) -> &str {
        self.0.get(name).map(String::as_str).unwrap_or_default()
    }
}

impl<S: Send + Sync> axum::extract::FromRequestParts<S> for AccountPath {
    type Rejection = axum::extract::rejection::PathRejection;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        state: &S,
    ) -> Result<Self, Self::Rejection> {
        let axum::extract::Path(params) =
            axum::extract::Path::from_request_parts(parts, state).await?;
        Ok(Self(params))
    }
}

pub const UNAVAILABILITY_EXPIRES_IN: i64 = 3 * 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Param<'a> {
    Username(&'a str),
    IdString(&'a str),
    Id(i64),
    AnyId(i64),
}

pub async fn set_account(state: &AppState, param: Param<'_>) -> AppResult<AccountRow> {
    match param {
        Param::Username(username) => {
            crate::models::account::find_local_bang(state.reading(), username).await
        }
        Param::IdString(id) => {
            let id = crate::auth::parse_id(id)?;
            crate::models::account::find_local_by_id(state.reading(), id).await
        }
        Param::Id(id) => crate::models::account::find_local_by_id(state.reading(), id).await,
        Param::AnyId(id) => crate::models::account::find(state.reading(), id).await,
    }
}

async fn user_of(state: &AppState, account_id: i64) -> AppResult<Option<(bool, bool)>> {
    Ok(sqlx::query_as::<_, (bool, bool)>(
        "SELECT approved, (confirmed_at IS NOT NULL) FROM users WHERE account_id = $1",
    )
    .bind(account_id)
    .fetch_optional(state.reading())
    .await?)
}

pub async fn check_account_approval(state: &AppState, account: &AccountRow) -> AppResult<()> {
    if !account.is_local() {
        return Ok(());
    }
    if let Some((approved, _)) = user_of(state, account.id).await? {
        if !approved {
            return Err(AppError::Status(404));
        }
    }
    Ok(())
}

pub async fn check_account_confirmation(state: &AppState, account: &AccountRow) -> AppResult<()> {
    if !account.is_local() {
        return Ok(());
    }
    match user_of(state, account.id).await? {
        Some((_, confirmed)) if confirmed => Ok(()),
        _ => Err(AppError::Status(404)),
    }
}

pub async fn check_account_suspension(
    state: &AppState,
    account: &AccountRow,
    skip_temporary_suspension_response: bool,
    skip_pending_deletion_response: bool,
) -> AppResult<Option<Response>> {
    let has_deletion_request =
        crate::app::lib::inline_renderer::has_deletion_request(state.reading(), account.id).await?;
    let decision = account.decision(has_deletion_request);

    if decision.is_permanently_unavailable() {
        return Ok(Some(unavailability_response(StatusCode::GONE)));
    }
    if (decision.is_suspended() && !skip_temporary_suspension_response)
        || (decision.is_deleted() && !skip_pending_deletion_response)
    {
        return Ok(Some(unavailability_response(StatusCode::FORBIDDEN)));
    }
    Ok(None)
}

fn unavailability_response(status: StatusCode) -> Response {
    let message = crate::vendor::rack::http_status_message(status.as_u16());
    let mut response =
        crate::app::controllers::concerns::api::error_handling::json_error(status, message);
    action_controller::expires_in(&mut response, UNAVAILABILITY_EXPIRES_IN, true);
    response
}

pub async fn require_account(
    state: &AppState,
    param: Param<'_>,
) -> AppResult<Result<AccountRow, Response>> {
    require_account_with_pending(state, param, false, false).await
}

pub async fn require_account_with_pending(
    state: &AppState,
    param: Param<'_>,
    skip_temporary_suspension_response: bool,
    skip_pending_deletion_response: bool,
) -> AppResult<Result<AccountRow, Response>> {
    let account = set_account(state, param).await?;
    check_account_approval(state, &account).await?;

    if let Some(response) = check_account_suspension(
        state,
        &account,
        skip_temporary_suspension_response,
        skip_pending_deletion_response,
    )
    .await?
    {
        return Ok(Err(response));
    }

    check_account_confirmation(state, &account).await?;
    Ok(Ok(account))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_unavailability_responses_carry_the_three_minute_public_window() {
        let gone = unavailability_response(StatusCode::GONE);
        assert_eq!(gone.status(), StatusCode::GONE);
        assert_eq!(
            gone.headers()
                .get(axum::http::header::CACHE_CONTROL)
                .and_then(|value| value.to_str().ok()),
            Some("max-age=180, public")
        );

        let forbidden = unavailability_response(StatusCode::FORBIDDEN);
        assert_eq!(forbidden.status(), StatusCode::FORBIDDEN);
    }
}
