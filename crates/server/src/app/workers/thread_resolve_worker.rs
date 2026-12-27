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

/// `child_status.thread = parent_status; child_status.save!`, through `before_validation
/// :set_conversation`: a reblog's original is the thread.
async fn set_thread(
    pool: &sqlx::PgPool,
    child: &StatusRow,
    parent_status_id: i64,
) -> AppResult<()> {
    let Some(mut thread) = StatusRow::find_by_id(pool, parent_status_id).await? else {
        return Ok(());
    };
    if let Some(reblog_of_id) = thread.reblog_of_id {
        thread = StatusRow::find(pool, reblog_of_id).await?;
    }
    sqlx::query(
        "UPDATE statuses \
         SET in_reply_to_id = $2, in_reply_to_account_id = $3, reply = TRUE, \
             conversation_id = COALESCE(conversation_id, $4), \
             updated_at = (now() AT TIME ZONE 'UTC') \
         WHERE id = $1",
    )
    .bind(child.id)
    .bind(thread.id)
    .bind(
        crate::models::status::carried_over_reply_to_account_id_from_row(&thread, child.account_id),
    )
    .bind(thread.conversation_id)
    .execute(pool)
    .await?;
    Ok(())
}
