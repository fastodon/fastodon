use redis::aio::ConnectionManager;
use redis::AsyncCommands;
use sqlx::PgPool;

use crate::app::lib::inline_renderer::{self, Renderer};
use crate::error::{AppError, AppResult};
use crate::models::account_conversation::AccountConversation;

pub fn timeline_id(account_id: i64) -> String {
    format!("timeline:direct:{account_id}")
}

pub fn message(payload: &serde_json::Value) -> String {
    crate::vendor::active_support_json::encode(&serde_json::json!({
        "event": "conversation",
        "payload": payload,
    }))
}

pub async fn perform(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    conversation_account_id: i64,
    now: chrono::DateTime<chrono::Utc>,
) -> AppResult<()> {
    let conversation = match AccountConversation::find(pool, conversation_account_id).await {
        Ok(conversation) => conversation,
        Err(AppError::NotFound) | Err(AppError::Db(sqlx::Error::RowNotFound)) => return Ok(()),
        Err(error) => return Err(error),
    };

    let payload = match inline_renderer::render_conversation(
        pool,
        redis,
        renderer,
        conversation.id,
        Some(conversation.account_id),
        now,
    )
    .await
    {
        Ok(payload) => payload,
        Err(AppError::NotFound) | Err(AppError::Db(sqlx::Error::RowNotFound)) => return Ok(()),
        Err(error) => return Err(error),
    };

    let _: usize = redis
        .publish(timeline_id(conversation.account_id), message(&payload))
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_channel_and_envelope_are_the_ones_the_streaming_server_expects() {
        assert_eq!(timeline_id(42), "timeline:direct:42");
        assert_eq!(
            message(&serde_json::json!({ "id": "7" })),
            r#"{"event":"conversation","payload":{"id":"7"}}"#
        );
    }
}
