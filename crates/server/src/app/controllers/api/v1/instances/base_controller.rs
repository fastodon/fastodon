use axum::http::header::VARY;
use axum::http::{HeaderMap, HeaderValue};
use axum::response::Response;

use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::AppState;

pub fn vary_by_nothing(response: &mut Response) {
    response
        .headers_mut()
        .insert(VARY, HeaderValue::from_static(""));
}

pub async fn current_user(headers: &HeaderMap, state: &AppState) -> AppResult<Option<CurrentUser>> {
    if headers.get(axum::http::header::AUTHORIZATION).is_none() {
        return Ok(None);
    }
    match CurrentUser::authenticate(headers, state).await {
        Ok(user) => Ok(Some(user)),
        Err(AppError::Unauthorized(_)) => Ok(None),
        Err(error) => Err(error),
    }
}
