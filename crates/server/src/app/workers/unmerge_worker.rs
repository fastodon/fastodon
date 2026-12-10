use redis::aio::ConnectionManager;

use crate::app::helpers::database_helper::Database;
use crate::app::lib::feed_manager;
use crate::app::workers::merge_worker::Target;
use crate::error::AppResult;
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

    match Target::from_name(target.unwrap_or(Target::DEFAULT.name())) {
        Some(Target::Home) => unmerge_from_home(db, redis, from_account_id, into_id).await,
        Some(Target::List) => unmerge_from_list(db, redis, from_account_id, into_id).await,
        None => Ok(()),
    }
}

async fn unmerge_from_home(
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
    feed_manager::unmerge_from_feed(
        db.reading(),
        redis,
        "home",
        into_account_id,
        from_account_id,
        aggregate,
    )
    .await
}

async fn unmerge_from_list(
    db: &Database,
    redis: &mut ConnectionManager,
    from_account_id: i64,
    into_list_id: i64,
) -> AppResult<()> {
    let Some(list) = List::find(db.writing(), into_list_id).await? else {
        return Ok(());
    };

    let aggregate = aggregates_reblogs_for_account(db.reading(), list.account_id).await?;
    feed_manager::unmerge_from_feed(
        db.reading(),
        redis,
        "list",
        list.id,
        from_account_id,
        aggregate,
    )
    .await
}
