use crate::app::lib::feed_manager;
use crate::app::lib::inline_renderer::{self, Renderer};
use crate::app::services::activitypub_context::Context;
use crate::app::services::activitypub_process_activity_service::ActorVerifier;
use crate::error::AppResult;
use crate::models::announcement::Announcement;
use crate::models::concerns::attachmentable::Storage;

pub fn message(payload: &serde_json::Value) -> String {
    crate::vendor::active_support_json::encode(&serde_json::json!({
        "event": "announcement",
        "payload": payload,
    }))
}

pub async fn perform<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    renderer: &Renderer,
    announcement_id: i64,
) -> AppResult<()> {
    let announcement = Announcement::find(context.pool, announcement_id).await?;

    let status_ids =
        crate::models::status::from_text(verifier, context, storage, &announcement.text).await?;
    let announcement = match announcement
        .write_status_ids(context.pool, &status_ids)
        .await
    {
        Ok(written) => written,
        Err(crate::error::AppError::Validation(_)) => announcement,
        Err(error) => return Err(error),
    };

    let announcement = if announcement.published {
        announcement
    } else {
        announcement
            .publish(context.pool, context.now.naive_utc())
            .await?
    };

    let mut redis = context.redis.clone();
    let payload = inline_renderer::render_announcement(
        context.pool,
        &mut redis,
        renderer,
        announcement.id,
        None,
        context.now,
    )
    .await?;
    let body = message(&payload);

    feed_manager::publish_to_active_home_timelines(context.pool, &mut redis, &body).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_envelope_names_the_announcement_event() {
        assert_eq!(
            message(&serde_json::json!({ "id": "1" })),
            r#"{"event":"announcement","payload":{"id":"1"}}"#
        );
    }
}
