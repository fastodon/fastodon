use redis::aio::ConnectionManager;

use crate::app::helpers::database_helper::Database;
use crate::app::lib::feed_manager;
use crate::app::services::precompute_feed_service::list_crutch;
use crate::error::AppResult;
use crate::models::feed;
use crate::models::list::List;
use crate::models::user::aggregates_reblogs_for_account;

pub async fn perform(
    db: &Database,
    redis: &mut ConnectionManager,
    from_account_id: i64,
    into_id: i64,
    target: Option<&str>,
) -> AppResult<()> {
    if crate::models::account::find_id(db.writing(), from_account_id)
        .await?
        .is_none()
    {
        return Ok(());
    }

    match target.unwrap_or("home") {
        "home" => merge_into_home(db, redis, from_account_id, into_id).await,
        "list" => merge_into_list(db, redis, from_account_id, into_id).await,
        _ => Ok(()),
    }
}

async fn merge_into_home(
    db: &Database,
    redis: &mut ConnectionManager,
    from_account_id: i64,
    into_account_id: i64,
) -> AppResult<()> {
    if crate::models::account::find_id(db.writing(), into_account_id)
        .await?
        .is_none()
    {
        return Ok(());
    }

    let aggregate = aggregates_reblogs_for_account(db.reading(), into_account_id).await?;
    let merged = feed_manager::merge_into_home(
        db.reading(),
        redis,
        from_account_id,
        into_account_id,
        aggregate,
    )
    .await;

    feed::regeneration_finished(redis, into_account_id).await?;
    merged
}

async fn merge_into_list(
    db: &Database,
    redis: &mut ConnectionManager,
    from_account_id: i64,
    into_list_id: i64,
) -> AppResult<()> {
    let Some(list) = List::find(db.writing(), into_list_id).await? else {
        return Ok(());
    };

    let aggregate = aggregates_reblogs_for_account(db.reading(), list.account_id).await?;
    feed_manager::merge_into_list(
        db.reading(),
        redis,
        from_account_id,
        list_crutch(&list),
        list.account_id,
        aggregate,
    )
    .await
}
