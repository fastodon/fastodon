use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::services::collection_payload;
use crate::app::services::notify_of_collection_update_service;
use crate::app::workers;
use crate::error::AppResult;
use crate::models::collection::{Collection, CollectionChanges};
use crate::models::tag::TagRow;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Params {
    pub name: Option<String>,
    pub description: Option<Option<String>>,
    pub language: Option<Option<String>>,
    pub sensitive: Option<bool>,
    pub discoverable: Option<bool>,
    pub tag_name: Option<Option<String>>,
}

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    collection: &mut Collection,
    params: &Params,
    supported_languages: &[&str],
    context: &crate::app::serializers::ap_serializer::Ctx,
) -> AppResult<()> {
    let tag_id = match &params.tag_name {
        None => None,
        Some(None) => Some(None),
        Some(Some(name)) => Some(
            TagRow::find_or_create_by_names_indexed(pool, redis, &[name])
                .await?
                .first()
                .map(|tag| tag.id),
        ),
    };
    let changes = CollectionChanges {
        name: params.name.clone(),
        description: params.description.clone(),
        language: params.language.clone(),
        sensitive: params.sensitive,
        discoverable: params.discoverable,
        tag_id,
    };
    let (updated, saved) = collection
        .update(pool, &changes, supported_languages)
        .await?;
    *collection = updated;

    notify_of_collection_update_service::call(pool, redis, collection, saved, false).await?;
    if saved.relevant() {
        workers::perform_async(
            redis,
            workers::activitypub_collection_raw_distribution(),
            vec![
                serde_json::json!(
                    collection_payload::update_json(pool, context, collection).await?
                ),
                serde_json::json!(collection.id),
            ],
        )
        .await?;
    }
    Ok(())
}
