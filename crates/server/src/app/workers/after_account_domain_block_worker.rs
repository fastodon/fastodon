use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::services::after_block_domain_from_account_service;
use crate::error::{AppError, AppResult};
use crate::models::account;

pub async fn perform(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    account_id: i64,
    domain: &str,
    ap_ctx: &crate::app::serializers::ap_serializer::Ctx,
) -> AppResult<()> {
    let account = match account::find(pool, account_id).await {
        Ok(account) => account,
        Err(AppError::NotFound) => return Ok(()),
        Err(error) => return Err(error),
    };

    after_block_domain_from_account_service::call(pool, redis, &account, domain, ap_ctx).await
}
