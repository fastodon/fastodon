use crate::app::services::activitypub_context::Context;
use crate::app::services::activitypub_process_activity_service::ActorVerifier;
use crate::app::services::fetch_remote_status_service;
use crate::app::workers;
use crate::error::AppResult;
use crate::models::concerns::attachmentable::Storage;
use crate::models::status::StatusRow;

pub async fn perform<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    child_status_id: i64,
    parent_url: &str,
    prefetched_body: Option<&str>,
    request_id: Option<&str>,
) -> AppResult<()> {
    let Some(child) = StatusRow::find_by_id(context.pool, child_status_id).await? else {
        return Ok(());
    };
    if child.in_reply_to_id.is_some() {
        return Ok(());
    }

    let mut parent_status_id = crate::app::lib::activitypub_tag_manager::uri_to_status_id(
        context.pool,
        Some(parent_url),
        context.tag_manager,
    )
    .await?;

    if parent_status_id.is_none() {
        parent_status_id = fetch_remote_status_service::call(
            verifier,
            context,
            storage,
            parent_url,
            prefetched_body,
            request_id,
            None,
        )
        .await?
        .and_then(crate::app::lib::entity_cache::status_id_from_outcome);
    }

    let Some(parent_status_id) = parent_status_id else {
        return Ok(());
    };

    set_thread(context.pool, &child, parent_status_id).await?;

    let created_at = child.created_at.and_utc().timestamp();
    if child
        .decision()
        .within_realtime_window(created_at, context.now.timestamp())
    {
        workers::perform_async(
            context.redis,
            workers::distribution(),
            vec![
                serde_json::Value::from(child_status_id),
                serde_json::json!({ "skip_notifications": true }),
            ],
        )
        .await?;
    }

    Ok(())
}

async fn set_thread(
    pool: &sqlx::PgPool,
    child: &StatusRow,
    parent_status_id: i64,
) -> AppResult<()> {
    let parent_account_id: Option<i64> =
        sqlx::query_scalar("SELECT account_id FROM statuses WHERE id = $1")
            .bind(parent_status_id)
            .fetch_optional(pool)
            .await?;
    sqlx::query(
        "UPDATE statuses \
         SET in_reply_to_id = $2, in_reply_to_account_id = $3, reply = TRUE, \
             updated_at = (now() AT TIME ZONE 'UTC') \
         WHERE id = $1",
    )
    .bind(child.id)
    .bind(parent_status_id)
    .bind(parent_account_id)
    .execute(pool)
    .await?;
    Ok(())
}
