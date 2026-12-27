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
    renderer: &crate::app::lib::inline_renderer::Renderer,
    payload_context: &crate::app::serializers::ap_hydrate::PayloadContext<'_>,
) -> AppResult<()> {
    let collection = Collection::find(pool, item.collection_id).await?;
    // `distribute_stamp_deletion!`: the stamp is the item's account's to delete.
    let Some(account_id) = item.account_id else {
        return item.revoke(pool).await;
    };
    // `serialize_payload(item, DeleteFeatureAuthorizationSerializer, signer: account,
    // always_sign: true)`.
    let (doc, signer) = crate::app::services::collection_payload::delete_feature_authorization(
        pool,
        &renderer.ctx,
        &collection,
        item,
    )
    .await?;
    let signed = crate::app::serializers::ap_hydrate::sign_always(
        pool,
        renderer,
        payload_context,
        &doc,
        &signer,
        true,
    )
    .await?;

    item.revoke(pool).await?;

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
