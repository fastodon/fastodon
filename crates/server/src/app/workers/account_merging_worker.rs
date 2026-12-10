use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};
use crate::models::account;
use crate::models::concerns::attachmentable::Storage;

pub async fn perform(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    storage: &Storage<'_>,
    account_id: i64,
) -> AppResult<()> {
    let account = match account::find(pool, account_id).await {
        Ok(account) => account,
        Err(AppError::NotFound) => return Ok(()),
        Err(error) => return Err(error),
    };

    if account.is_local() {
        return Ok(());
    }

    let duplicate_ids: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM accounts WHERE uri = $1 AND id <> $2 ORDER BY id ASC")
            .bind(&account.uri)
            .bind(account.id)
            .fetch_all(pool)
            .await?;

    for duplicate in account::find_by_ids(pool, &duplicate_ids).await? {
        account.merge_with(pool, redis, duplicate.id).await?;
        account::destroy(pool, redis, storage, &duplicate).await?;
    }

    Ok(())
}
