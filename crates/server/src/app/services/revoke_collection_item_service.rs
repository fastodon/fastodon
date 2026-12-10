use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::workers;
use crate::error::AppResult;
use crate::models::account;
use crate::models::collection::Collection;
use crate::models::collection_item::CollectionItem;

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    item: &mut CollectionItem,
    payload: impl FnOnce(&CollectionItem) -> String,
) -> AppResult<()> {
    let collection = Collection::find(pool, item.collection_id).await?;

    item.revoke(pool).await?;

    // `distribute_stamp_deletion!`
    let Some(account_id) = item.account_id else {
        return Ok(());
    };
    let signed = payload(item);

    if collection.is_remote() {
        let owner = account::find(pool, collection.account_id).await?;
        workers::perform_async(
            redis,
            workers::activitypub_delivery(),
            vec![
                serde_json::json!(signed),
                serde_json::json!(account_id),
                serde_json::json!(owner.inbox_url),
            ],
        )
        .await?;
    }

    workers::perform_async(
        redis,
        workers::activitypub_collection_raw_distribution(),
        vec![serde_json::json!(signed), serde_json::json!(collection.id)],
    )
    .await?;

    Ok(())
}
