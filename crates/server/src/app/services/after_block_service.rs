use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::lib::feed_manager;
use crate::error::AppResult;
use crate::models::account::AccountRow;
use crate::models::user::aggregates_reblogs_for_account;

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    account: &AccountRow,
    target: &AccountRow,
) -> AppResult<()> {
    let aggregate_reblogs = aggregates_reblogs_for_account(pool, account.id).await?;
    feed_manager::clear_from_feed(
        pool,
        redis,
        "home",
        account.id,
        target.id,
        aggregate_reblogs,
    )
    .await?;
    feed_manager::clear_from_lists(pool, redis, account.id, target.id, aggregate_reblogs).await?;
    sqlx::query("DELETE FROM notification_requests WHERE account_id=$1 AND from_account_id=$2")
        .bind(account.id)
        .bind(target.id)
        .execute(pool)
        .await?;
    sqlx::query("DELETE FROM notifications WHERE account_id=$1 AND from_account_id=$2")
        .bind(account.id)
        .bind(target.id)
        .execute(pool)
        .await?;
    sqlx::query(
        "DELETE FROM account_conversations WHERE account_id=$1 AND $2=ANY(participant_account_ids)",
    )
    .bind(account.id)
    .bind(target.id)
    .execute(pool)
    .await?;
    Ok(())
}
