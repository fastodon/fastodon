use redis::aio::ConnectionManager;

use crate::config::cache;
use crate::error::AppResult;

pub const DEFAULT_EXPIRES_IN: i64 = 3 * 60;

pub fn cache_key(controller: &str, action: &str) -> String {
    format!("{controller}/{action}")
}

pub async fn render_with_cache<F, Fut>(
    redis: &mut ConnectionManager,
    key: &str,
    expires_in: i64,
    render: F,
) -> AppResult<String>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = AppResult<String>>,
{
    if let Some(body) = cache::read_raw(redis, key).await? {
        return Ok(body);
    }
    let body = render().await?;
    cache::write_raw_with_expiry(redis, key, &body, expires_in).await?;
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_joins_the_controller_and_the_action() {
        assert_eq!(
            cache_key("api/v1/instances/peers", "index"),
            "api/v1/instances/peers/index"
        );
    }
}
