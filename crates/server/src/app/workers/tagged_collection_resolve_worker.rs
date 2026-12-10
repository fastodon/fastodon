use crate::app::services::activitypub_context::Context;
use crate::app::services::activitypub_fetch_remote_featured_collection_service as fetch_remote_featured_collection_service;
use crate::app::services::activitypub_process_activity_service::ActorVerifier;
use crate::error::AppResult;
use crate::models::concerns::attachmentable::Storage;
use crate::models::status::StatusRow;

pub async fn perform<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    status_id: i64,
    uri: &str,
    request_id: Option<&str>,
) -> AppResult<()> {
    if StatusRow::find_by_id(context.pool, status_id)
        .await?
        .is_none()
    {
        return Ok(());
    }

    let mut collection_id = crate::app::lib::activitypub_tag_manager::uri_to_resource(
        context.pool,
        Some(uri),
        crate::app::lib::activitypub_tag_manager::ResourceKind::Collection,
        context.tag_manager,
        context.ostatus,
    )
    .await?
    .map(|resolved| resolved.id);

    if collection_id.is_none() {
        let _ = (verifier, storage);
        collection_id =
            fetch_remote_featured_collection_service::call(context, uri, None, None, request_id)
                .await?
                .map(|collection| collection.id);
    }

    let Some(collection_id) = collection_id else {
        return Ok(());
    };

    sqlx::query(
        "INSERT INTO tagged_objects (status_id, ap_type, object_id, object_type, created_at, updated_at) \
         VALUES ($1, 'FeaturedCollection', $2, 'Collection', (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC')) \
         ON CONFLICT (status_id, object_type, object_id) \
         WHERE object_type IS NOT NULL AND object_id IS NOT NULL \
         DO UPDATE SET ap_type = EXCLUDED.ap_type, updated_at = EXCLUDED.updated_at",
    )
    .bind(status_id)
    .bind(collection_id)
    .execute(context.pool)
    .await?;

    Ok(())
}
