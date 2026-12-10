use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::workers;
use crate::config::MastodonConfig;
use crate::error::AppResult;
use crate::models::domain_allow::DomainAllow;

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    config: &MastodonConfig,
    domain_allow: &DomainAllow,
) -> AppResult<()> {
    if config.limited_federation_mode {
        sqlx::query(
            "UPDATE accounts SET suspended_at = (now() AT TIME ZONE 'UTC'), \
             updated_at = (now() AT TIME ZONE 'UTC') \
             WHERE domain IS NOT DISTINCT FROM $1",
        )
        .bind(&domain_allow.domain)
        .execute(pool)
        .await?;

        workers::perform_async(
            redis,
            workers::after_unallow_domain(),
            vec![serde_json::json!(domain_allow.domain)],
        )
        .await?;
    }

    crate::models::domain_allow::destroy(pool, domain_allow.id).await?;
    Ok(())
}
