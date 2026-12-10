use sqlx::PgPool;

use crate::error::AppResult;

use super::account_reach_finder::{account_inboxes, deduplicate};

pub async fn find_inboxes(pool: &PgPool, collection_id: i64) -> AppResult<Vec<String>> {
    let account_id: i64 = sqlx::query_scalar("SELECT account_id FROM collections WHERE id=$1")
        .bind(collection_id)
        .fetch_one(pool)
        .await?;
    let mut result = super::account_reach_finder::find_inboxes(pool, account_id).await?;
    let member_ids: Vec<i64> = sqlx::query_scalar(
        "SELECT account_id FROM collection_items \
         WHERE collection_id=$1 AND state IN (0,1) AND account_id IS NOT NULL",
    )
    .bind(collection_id)
    .fetch_all(pool)
    .await?;
    result.extend(account_inboxes(pool, &member_ids).await?);
    Ok(deduplicate(result))
}
