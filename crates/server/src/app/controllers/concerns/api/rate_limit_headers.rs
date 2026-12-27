use axum::http::HeaderValue;
use axum::response::Response;

use crate::app::lib::rate_limiter::{Family, RateLimiter};
use crate::error::AppResult;
use crate::AppState;

pub const LIMIT_HEADER: &str = "x-ratelimit-limit";
pub const REMAINING_HEADER: &str = "x-ratelimit-remaining";
pub const RESET_HEADER: &str = "x-ratelimit-reset";

pub async fn override_rate_limit_headers(
    response: &mut Response,
    state: &AppState,
    account_id: i64,
    family: Family,
) -> AppResult<()> {
    let now = chrono::Utc::now();
    let mut redis = state.redis.clone();
    let limiter = RateLimiter::new(account_id, family, now.timestamp());
    let headers = limiter.to_headers(&mut redis, now).await?;

    for (name, value) in [
        (LIMIT_HEADER, headers.limit),
        (REMAINING_HEADER, headers.remaining),
        (RESET_HEADER, headers.reset),
    ] {
        if let Ok(value) = HeaderValue::from_str(&value) {
            response.headers_mut().insert(name, value);
        }
    }
    Ok(())
}

/// `override_rate_limit_headers action, family:`: an `around_action` whose `ensure` gives the
/// response, an error's included, the family's headers. (The comparison with the global
/// throttle's headers happens in the rack_attack layer, which runs after.)
pub async fn with_rate_limit_headers(
    state: &AppState,
    account_id: i64,
    family: Family,
    result: AppResult<Response>,
) -> Response {
    use axum::response::IntoResponse;
    let mut response = result.into_response();
    match override_rate_limit_headers(&mut response, state, account_id, family).await {
        Ok(()) => response,
        Err(error) => error.into_response(),
    }
}
