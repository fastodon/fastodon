use axum::extract::State;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::Value;

use crate::app::serializers::oauth_userinfo_serializer::OAuthUserinfo;
use crate::auth::OptionalCurrentUser;
use crate::error::{AppError, AppResult};
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/oauth/userinfo", get(show))
        .route("/oauth/userinfo", post(show))
}

pub async fn show(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
) -> AppResult<Json<Value>> {
    let user = user
        .0
        .ok_or_else(|| AppError::Unauthorized("The access token is invalid".to_owned()))?;
    user.require_scope(&["profile"])?;
    user.require_user()?;

    let account = crate::models::account::find(state.reading(), user.account_id).await?;

    Ok(Json(
        OAuthUserinfo::from_account(&state.runtime.renderer, &account).as_json(),
    ))
}
