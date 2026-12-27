use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::lib::inline_renderer::Renderer;
use crate::app::services::unfavourite_service;
use crate::error::{AppError, AppResult};
use crate::models::account;
use crate::models::status::StatusRow;

pub async fn perform(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    account_id: i64,
    status_id: i64,
) -> AppResult<()> {
    let result = async {
        let account = account::find(pool, account_id).await?;
        let status = StatusRow::find(pool, status_id).await?;
        unfavourite_service::call(pool, redis, &account, &status, &renderer.ctx).await?;
        Ok(())
    }
    .await;
    match result {
        Err(AppError::NotFound) => Ok(()),
        other => other,
    }
}
