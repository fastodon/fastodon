use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::serializers::ap_serializer::Ctx;
use crate::app::services::collection_payload;
use crate::app::workers;
use crate::error::{AppError, AppResult};
use crate::models::account::{self, AccountRow};
use crate::models::collection::Collection;
use crate::models::collection_item::CollectionItem;
use crate::policies::status_policy::AccountRelationshipPolicy;

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    collection: &Collection,
    featured_account: &AccountRow,
    context: &Ctx,
) -> AppResult<CollectionItem> {
    if !collection.local {
        return Err(AppError::Internal("ArgumentError".to_owned()));
    }
    let owner = account::find(pool, collection.account_id).await?;
    let policy = AccountRelationshipPolicy::load(pool, featured_account.id, Some(owner.id)).await?;
    if !policy.feature() {
        return Err(AppError::NotPermitted);
    }
    let item = CollectionItem::create(pool, collection, featured_account).await?;

    if featured_account.is_local() {
        workers::perform_async(
            redis,
            workers::local_notification(),
            vec![
                serde_json::json!(featured_account.id),
                serde_json::json!(item.id),
                serde_json::json!("CollectionItem"),
                serde_json::json!("added_to_collection"),
            ],
        )
        .await?;
        workers::perform_async(
            redis,
            workers::activitypub_collection_raw_distribution(),
            vec![
                serde_json::json!(
                    collection_payload::add_item_json(pool, context, collection, &item).await?
                ),
                serde_json::json!(collection.id),
            ],
        )
        .await?;
    } else {
        workers::perform_async(
            redis,
            workers::activitypub_feature_request(),
            vec![serde_json::json!(item.id)],
        )
        .await?;
    }
    Ok(item)
}
