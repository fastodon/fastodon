use chrono::{DateTime, Utc};
use sqlx::PgPool;

use crate::error::AppResult;
use crate::models::fasp::provider::Provider;

pub enum Outcome {
    Skipped,
    Ran(Result<(), crate::app::lib::fasp_request::PerformError>),
}

/// `with_provider(provider) { announce(...) }`: POSTs `body` to the provider's announcements
/// endpoint when `send`, keeping the provider's availability up to date either way.
pub async fn announce(
    pool: &PgPool,
    redis: &mut redis::aio::ConnectionManager,
    environment: &crate::app::lib::request::Environment,
    provider: &Provider,
    body: &serde_json::Value,
    send: bool,
    now: DateTime<Utc>,
) -> AppResult<Outcome> {
    with_provider(pool, provider, now, || async {
        if !send {
            return Ok(());
        }
        crate::app::lib::fasp_request::perform(
            pool,
            redis,
            environment,
            provider,
            "post",
            "/data_sharing/v0/announcements",
            Some(body),
            now,
        )
        .await
        .map(|_| ())
    })
    .await
}

pub async fn with_provider<F, Fut>(
    pool: &PgPool,
    provider: &Provider,
    now: DateTime<Utc>,
    body: F,
) -> AppResult<Outcome>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Result<(), crate::app::lib::fasp_request::PerformError>>,
{
    if !provider.confirmed || !provider.is_available(pool, now).await? {
        return Ok(Outcome::Skipped);
    }

    let result = body().await;
    let was_available = provider.is_available(pool, now).await?;
    provider.update_availability(pool, now).await?;

    match result {
        Err(error) if error.is_connection_error() && !was_available => Ok(Outcome::Ran(Ok(()))),
        other => Ok(Outcome::Ran(other)),
    }
}
