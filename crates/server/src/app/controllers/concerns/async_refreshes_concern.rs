use axum::http::HeaderValue;
use axum::response::Response;

use crate::error::{AppError, AppResult};
use crate::models::async_refresh::AsyncRefresh;

pub const ASYNC_REFRESH_HEADER: &str = "mastodon-async-refresh";
pub const ASYNC_REFRESH_ID_HEADER: &str = "mastodon-async-refresh-id";

pub fn add_async_refresh_header(
    response: &mut Response,
    refresh: &AsyncRefresh,
    secret_key_base: &str,
    retry_seconds: i64,
) -> AppResult<()> {
    let verifier = crate::models::async_refresh::verifier(secret_key_base);
    let mut value = format!("id=\"{}\", retry={retry_seconds}", refresh.id(&verifier));
    if let Some(result_count) = refresh.result_count() {
        value.push_str(&format!(", result_count={result_count}"));
    }
    response.headers_mut().insert(
        ASYNC_REFRESH_HEADER,
        HeaderValue::from_str(&value).map_err(|error| AppError::Internal(error.to_string()))?,
    );
    Ok(())
}
