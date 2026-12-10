use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::lib::feed_manager;
use crate::app::lib::inline_renderer::{self, Renderer};
use crate::error::{AppError, AppResult};
use crate::models::announcement::{Announcement, Reaction};

pub fn message(payload: &serde_json::Value) -> String {
    crate::vendor::active_support_json::encode(&serde_json::json!({
        "event": "announcement.reaction",
        "payload": payload,
    }))
}

pub async fn perform(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    announcement_id: i64,
    name: &str,
) -> AppResult<()> {
    let announcement = match Announcement::find(pool, announcement_id).await {
        Ok(announcement) => announcement,
        Err(AppError::NotFound) | Err(AppError::Db(sqlx::Error::RowNotFound)) => return Ok(()),
        Err(error) => return Err(error),
    };

    let reaction = announcement
        .reactions(pool, None)
        .await?
        .into_iter()
        .find(|reaction| reaction.name == name)
        .unwrap_or_else(|| Reaction {
            name: name.to_owned(),
            custom_emoji_id: None,
            count: 0,
            me: false,
            custom_emoji: None,
        });

    let mut payload = crate::app::serializers::ap_serializer::render_rest(
        &inline_renderer::reaction_doc(renderer, &reaction, None),
    );
    if let Some(map) = payload.as_object_mut() {
        map.insert(
            "announcement_id".to_owned(),
            serde_json::Value::String(announcement_id.to_string()),
        );
    }
    let body = message(&payload);

    feed_manager::publish_to_active_home_timelines(pool, redis, &body).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_envelope_names_the_announcement_reaction_event() {
        assert_eq!(
            message(&serde_json::json!({ "name": "🐘", "announcement_id": "3" })),
            r#"{"event":"announcement.reaction","payload":{"name":"🐘","announcement_id":"3"}}"#
        );
    }
}
