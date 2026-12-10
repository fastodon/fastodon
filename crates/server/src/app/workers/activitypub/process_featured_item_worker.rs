use crate::app::services::activitypub_context::Context;
use crate::app::services::activitypub_process_featured_item_service::{self, Outcome};
use crate::error::{AppError, AppResult};
use crate::models::collection::Collection;
use crate::models::concerns::attachmentable::Storage;

pub async fn perform(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    collection_id: i64,
    uri_or_object: &serde_json::Value,
    position: Option<i32>,
    request_id: Option<&str>,
) -> AppResult<Option<Outcome>> {
    let collection = match Collection::find(context.pool, collection_id).await {
        Ok(collection) => collection,
        Err(AppError::NotFound) => return Ok(None),
        Err(error) => return Err(error),
    };

    activitypub_process_featured_item_service::call(
        context,
        storage,
        &collection,
        uri_or_object,
        position,
        request_id,
    )
    .await
    .map(Some)
}
