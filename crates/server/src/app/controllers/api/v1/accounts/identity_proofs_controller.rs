use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::Value;

use crate::app::controllers::concerns::deprecation_concern;
use crate::auth::CurrentUser;
use crate::error::AppResult;
use crate::AppState;

pub fn deprecated_on() -> chrono::NaiveDate {
    chrono::NaiveDate::from_ymd_opt(2022, 3, 30).expect("2022-03-30 is a date")
}

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/accounts/{account_id}/identity_proofs", get(index))
}

pub async fn index(user: CurrentUser) -> AppResult<Response> {
    user.require_user()?;

    let mut response = Json(Value::Array(Vec::new())).into_response();
    deprecation_concern::deprecate_api(&mut response, deprecated_on(), None);
    Ok(response)
}
