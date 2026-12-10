use redis::aio::ConnectionManager;

use crate::app::helpers::database_helper::Database;
use crate::app::services::precompute_feed_service;
use crate::error::{AppError, AppResult};

pub async fn perform(
    db: &Database,
    redis: &mut ConnectionManager,
    account_id: i64,
) -> AppResult<()> {
    let found = crate::models::account::find_id(db.writing(), account_id).await?;

    if found.is_none() {
        return Ok(());
    }

    match precompute_feed_service::call(db.reading(), redis, account_id, false).await {
        Err(AppError::NotFound) => Ok(()),
        other => other,
    }
}
