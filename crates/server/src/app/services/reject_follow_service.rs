use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::services::unblock_service::delivers_to;
use crate::app::workers;
use crate::error::{AppError, AppResult};
use crate::models::account::AccountRow;
use crate::models::follow_request::FollowRequest;

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    source: &AccountRow,
    target: &AccountRow,
    payload: impl FnOnce(&FollowRequest) -> String,
) -> AppResult<FollowRequest> {
    let follow_request = FollowRequest::find_by_pair(pool, source.id, target.id)
        .await?
        .ok_or(AppError::NotFound)?;

    follow_request.reject(pool, redis).await?;

    if delivers_to(source) {
        workers::perform_async(
            redis,
            workers::activitypub_delivery(),
            vec![
                serde_json::json!(payload(&follow_request)),
                serde_json::json!(follow_request.target_account_id),
                serde_json::json!(source.inbox_url),
            ],
        )
        .await?;
    }

    Ok(follow_request)
}
