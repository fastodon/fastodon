use axum::extract::{Path, State};
use axum::http::header::CONTENT_TYPE;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;

use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1_alpha/async_refreshes/{id}", get(show))
}

pub async fn show(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Response> {
    user.require_scope(&["read"])?;

    let secret = crate::config::env::get(&state.env, "SECRET_KEY_BASE").unwrap_or_default();
    let verifier = crate::models::async_refresh::verifier(secret);
    let mut redis = state.redis.clone();

    let refresh = crate::models::async_refresh::AsyncRefresh::find(&mut redis, &verifier, &id)
        .await?
        .ok_or(AppError::NotFound)?;

    Ok((
        [(
            CONTENT_TYPE,
            crate::support::action_dispatch::mime::JSON_UTF8,
        )],
        refresh.to_json(&verifier),
    )
        .into_response())
}
