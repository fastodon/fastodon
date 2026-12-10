use redis::aio::ConnectionManager;

use crate::app::helpers::database_helper::Database;
use crate::app::lib::feed_manager;
use crate::error::AppResult;
use crate::models::account;
use crate::models::user::aggregates_reblogs_for_account;

pub async fn perform(
    db: &Database,
    redis: &mut ConnectionManager,
    account_id: i64,
    target_account_id: i64,
) -> AppResult<()> {
    let accounts = account::find_by_ids(db.writing(), &[account_id, target_account_id]).await?;
    if accounts.len() < 2 {
        return Ok(());
    }
    let aggregate_reblogs = aggregates_reblogs_for_account(db.reading(), account_id).await?;
    feed_manager::clear_from_feed(
        db.reading(),
        redis,
        "home",
        account_id,
        target_account_id,
        aggregate_reblogs,
    )
    .await?;
    feed_manager::clear_from_lists(
        db.reading(),
        redis,
        account_id,
        target_account_id,
        aggregate_reblogs,
    )
    .await
}
