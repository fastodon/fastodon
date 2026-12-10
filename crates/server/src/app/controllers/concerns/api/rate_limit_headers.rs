use axum::http::HeaderValue;
use axum::response::Response;

use crate::app::lib::rate_limiter::{Family, RateLimiter};
use crate::error::{AppError, AppResult};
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
    let headers = limiter
        .to_headers(&mut redis, now)
        .await
        .map_err(|error| match error {
            crate::app::lib::rate_limiter::Error::RateLimitExceeded => AppError::RateLimitExceeded,
            crate::app::lib::rate_limiter::Error::Redis(error) => AppError::Redis(error),
        })?;

    if supersedes(response, &headers.remaining) {
        return Ok(());
    }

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

fn supersedes(response: &Response, remaining: &str) -> bool {
    let Some(existing) = response
        .headers()
        .get(REMAINING_HEADER)
        .and_then(|value| value.to_str().ok())
    else {
        return false;
    };
    crate::vendor::ruby_coerce::to_i(remaining) > crate::vendor::ruby_coerce::to_i(existing)
}
