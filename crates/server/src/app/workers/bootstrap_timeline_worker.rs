use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::services::bootstrap_timeline_service;
use crate::config::MastodonConfig;
use crate::error::AppResult;
use crate::models::account;

pub async fn perform(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    config: &MastodonConfig,
    account_id: i64,
    root_url: Option<&str>,
    ap_ctx: &crate::app::serializers::ap_serializer::Ctx,
) -> AppResult<()> {
    let account = account::find(pool, account_id).await?;
    bootstrap_timeline_service::call(pool, redis, config, &account, root_url, ap_ctx).await
}
