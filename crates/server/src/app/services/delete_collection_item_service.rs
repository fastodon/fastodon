use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::workers;
use crate::error::AppResult;
use crate::models::collection::Collection;
use crate::models::collection_item::CollectionItem;

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    item: &mut CollectionItem,
    revoke: bool,
    ctx: &crate::app::serializers::ap_serializer::Ctx,
) -> AppResult<()> {
    let collection = Collection::find(pool, item.collection_id).await?;

    if collection.is_remote() {
        return item.destroy(pool).await;
    }
    // `RemoveFeaturedItemSerializer`.
    let payload =
        crate::app::services::collection_payload::remove_item_json(pool, ctx, &collection, item)
            .await?;

    if revoke {
        item.revoke(pool).await?;
    } else {
        item.destroy(pool).await?;
    }

    workers::perform_async(
        redis,
        workers::activitypub_collection_raw_distribution(),
        vec![serde_json::json!(payload), serde_json::json!(collection.id)],
    )
    .await?;

    Ok(())
}
