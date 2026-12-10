use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::workers;
use crate::error::AppResult;
use crate::models::account::{self, AccountRow};
use crate::models::favourite::Favourite;
use crate::models::status::StatusRow;
use crate::models::trends;

pub const INTERACTIONS_KEY: &str = "activity:interactions";

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    account: &AccountRow,
    status: &StatusRow,
    now: chrono::DateTime<chrono::Utc>,
    payload: impl FnOnce(&Favourite) -> String,
) -> AppResult<Favourite> {
    if let Some(existing) = Favourite::find_by_pair(pool, account.id, status.id).await? {
        return Ok(existing);
    }

    let favourite = Favourite::create(pool, redis, account.id, status.id).await?;

    trends::statuses::register(pool, redis, status, now).await?;

    let author = account::find(pool, status.account_id).await?;
    if author.is_local() {
        workers::perform_async(
            redis,
            workers::local_notification(),
            vec![
                serde_json::json!(status.account_id),
                serde_json::json!(favourite.id),
                serde_json::json!("Favourite"),
                serde_json::json!("favourite"),
            ],
        )
        .await?;
    } else if crate::app::services::unblock_service::delivers_to(&author) {
        workers::perform_async(
            redis,
            workers::activitypub_delivery(),
            vec![
                serde_json::json!(payload(&favourite)),
                serde_json::json!(favourite.account_id),
                serde_json::json!(author.inbox_url),
            ],
        )
        .await?;
    }

    crate::app::lib::activity_tracker::increment(redis, INTERACTIONS_KEY).await?;

    Ok(favourite)
}
