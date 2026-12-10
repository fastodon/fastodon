use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::services::collection_payload;
use crate::app::workers;
use crate::error::AppResult;
use crate::models::account;
use crate::models::collection::Collection;

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    collection: &Collection,
    context: &crate::app::serializers::ap_serializer::Ctx,
) -> AppResult<()> {
    let account_ids: Vec<i64> = sqlx::query_scalar(
        "SELECT account_id FROM collection_items \
         WHERE collection_id = $1 AND account_id IS NOT NULL ORDER BY id ASC",
    )
    .bind(collection.id)
    .fetch_all(pool)
    .await?;
    let owner = account::find(pool, collection.account_id).await?;
    collection.destroy(pool).await?;
    let activity = collection_payload::remove_json(pool, context, collection).await?;

    for account_id in account_ids {
        workers::perform_async(
            redis,
            workers::activitypub_delivery(),
            vec![
                serde_json::json!(&activity),
                serde_json::json!(account_id),
                serde_json::json!(&owner.inbox_url),
            ],
        )
        .await?;
    }
    workers::perform_async(
        redis,
        workers::activitypub_account_raw_distribution(),
        vec![
            serde_json::json!(activity),
            serde_json::json!(collection.account_id),
        ],
    )
    .await?;
    Ok(())
}
