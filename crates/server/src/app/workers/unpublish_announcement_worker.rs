use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::lib::feed_manager;
use crate::error::AppResult;

pub fn payload(announcement_id: i64) -> String {
    crate::vendor::active_support_json::encode(&serde_json::json!({
        "event": "announcement.delete",
        "payload": announcement_id.to_string(),
    }))
}

pub async fn perform(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    announcement_id: i64,
) -> AppResult<()> {
    let body = payload(announcement_id);

    feed_manager::publish_to_active_home_timelines(pool, redis, &body).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_envelope_names_the_delete_event_and_stringifies_the_id() {
        assert_eq!(
            payload(42),
            r#"{"event":"announcement.delete","payload":"42"}"#
        );
    }
}
