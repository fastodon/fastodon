use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::services::after_block_service;
use crate::error::AppResult;
use crate::models::account;

pub async fn perform(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    account_id: i64,
    target_account_id: i64,
) -> AppResult<()> {
    let account = account::find(pool, account_id).await?;
    let target = account::find(pool, target_account_id).await?;
    after_block_service::call(pool, redis, &account, &target).await
}
