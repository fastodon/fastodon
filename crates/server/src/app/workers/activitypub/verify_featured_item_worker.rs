use crate::app::helpers::json_ld_helper::FetchError;
use crate::app::services::activitypub_context::Context;
use crate::app::services::activitypub_verify_featured_item_service as verify_featured_item_service;
use crate::error::{AppError, AppResult};
use crate::models::collection_item::CollectionItem;
use crate::models::concerns::attachmentable::Storage;

pub async fn perform(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    collection_item_id: i64,
    approval_uri: Option<&str>,
    request_id: Option<&str>,
) -> AppResult<()> {
    let mut item = match CollectionItem::find(context.pool, collection_item_id).await {
        Ok(item) => item,
        Err(AppError::NotFound) => return Ok(()),
        Err(error) => return Err(error),
    };

    match verify_featured_item_service::call(context, storage, &mut item, approval_uri, request_id)
        .await?
    {
        Ok(_) => Ok(()),
        Err(FetchError::UnexpectedResponse(code))
            if !crate::app::helpers::json_ld_helper::response_error_unsalvageable(code) =>
        {
            Err(AppError::Internal(format!(
                "unexpected response: HTTP {code}"
            )))
        }
        Err(FetchError::UnexpectedResponse(_)) => Ok(()),
        Err(FetchError::Request(error)) => Err(error.into()),
    }
}
