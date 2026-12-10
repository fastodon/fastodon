use redis::aio::ConnectionManager;

use crate::app::helpers::database_helper::Database;
use crate::app::lib::feed_manager;
use crate::error::AppResult;
use crate::models::user::aggregates_reblogs_for_account;

pub async fn perform(
    db: &Database,
    redis: &mut ConnectionManager,
    from_tag_id: i64,
    into_account_id: i64,
) -> AppResult<()> {
    let pool = db.writing();

    let tag: Option<i64> = sqlx::query_scalar("SELECT id FROM tags WHERE id = $1")
        .bind(from_tag_id)
        .fetch_optional(pool)
        .await?;
    let account = crate::models::account::find_id(pool, into_account_id).await?;

    if tag.is_none() || account.is_none() {
        return Ok(());
    }

    let aggregate = aggregates_reblogs_for_account(db.reading(), into_account_id).await?;
    feed_manager::unmerge_tag_from_home(
        db.reading(),
        redis,
        from_tag_id,
        into_account_id,
        aggregate,
    )
    .await
}
