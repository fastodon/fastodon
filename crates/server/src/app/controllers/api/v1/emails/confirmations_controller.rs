use axum::extract::{Request, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::app::lib::validation_error_formatter::ToEntry;
use crate::auth::{AccessToken, OptionalCurrentUser};
use crate::error::{AppError, AppResult};
use crate::models::concerns::user::confirmation;
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub const NOT_OWNED_BY_APPLICATION: &str =
    "This method is only available to the application the user originally signed-up with";

pub const ALREADY_CONFIRMED: &str =
    "This method is only available while the e-mail is awaiting confirmation";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/emails/confirmations", post(create))
        .route("/api/v1/emails/check_confirmation", get(check))
}

pub async fn create(
    State(state): State<AppState>,
    user: AccessToken,
    request: Request,
) -> AppResult<Json<Value>> {
    user.require_scope(&["write", "write:accounts"])?;

    let created_by_application_id: Option<i64> =
        sqlx::query_scalar("SELECT created_by_application_id FROM users WHERE id = $1")
            .bind(user.user_id)
            .fetch_optional(state.reading())
            .await?
            .flatten();
    if user.user_id == 0
        || created_by_application_id.is_none()
        || created_by_application_id != user.application_id
    {
        return Err(AppError::Forbidden(NOT_OWNED_BY_APPLICATION.to_owned()));
    }

    let Some(current) = confirmation::load(state.writing(), user.user_id).await? else {
        return Err(AppError::NotFound);
    };
    if current.is_confirmed() && !current.pending_reconfirmation() {
        return Err(AppError::Forbidden(ALREADY_CONFIRMED.to_owned()));
    }

    let params = Parameters::from_request(request).await?;
    let now = chrono::Utc::now();
    let mut redis = state.redis.clone();

    if let Some(email) = params.string("email") {
        let mut persisted =
            crate::models::user::PersistedUser::find(state.writing(), user.user_id).await?;
        persisted
            .change_email(state.writing(), &mut redis, &email, now)
            .await?;
    }

    let locale = crate::models::user::mailer_locale();
    confirmation::resend_confirmation_instructions(
        state.writing(),
        &mut redis,
        user.user_id,
        &locale,
        now,
    )
    .await?
    .map_err(|error| AppError::Validation(error.message().to_owned()))?;

    Ok(Json(json!({})))
}

/// `authorize_if_got_token!` then `require_authenticated_user!`: the page that waits for the
/// confirmation asks with the session cookie, an app with its token.
pub async fn check(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
) -> AppResult<Json<Value>> {
    user.require_scope(&["read", "read:accounts"])?;
    let Some(user) = user.resource_owner() else {
        return Err(AppError::Unauthorized(
            crate::app::controllers::api::base_controller::UNAUTHENTICATED_MESSAGE.to_owned(),
        ));
    };
    let confirmed: bool =
        sqlx::query_scalar("SELECT confirmed_at IS NOT NULL FROM users WHERE id = $1")
            .bind(user.user_id)
            .fetch_one(state.reading())
            .await?;
    Ok(Json(Value::Bool(confirmed)))
}
