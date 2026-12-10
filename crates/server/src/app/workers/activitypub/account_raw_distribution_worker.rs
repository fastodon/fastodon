use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::error::AppResult;

pub async fn perform(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    json: &str,
    source_account_id: i64,
    exclude_inboxes: &[String],
) -> AppResult<()> {
    if crate::models::account::find_by_id(pool, source_account_id)
        .await?
        .is_none()
    {
        return Ok(());
    }

    let inboxes =
        crate::app::lib::account_reach_finder::find_inboxes(pool, source_account_id).await?;
    super::raw_distribution_worker::distribute(
        redis,
        json,
        source_account_id,
        inboxes,
        exclude_inboxes,
        serde_json::json!({}),
    )
    .await
}
