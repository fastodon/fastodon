use redis::aio::ConnectionManager;
use redis::AsyncCommands;
use sqlx::PgPool;

use crate::error::AppResult;
use crate::models::notification_permission::NotificationPermission;
use crate::models::notification_request::NotificationRequest;

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    request: &NotificationRequest,
) -> AppResult<NotificationRequest> {
    NotificationPermission::create(pool, request.account_id, request.from_account_id).await?;
    let key = format!("notification_unfilter_jobs:{}", request.account_id);
    let _: i64 = redis.incr(&key, 1).await?;
    let _: bool = redis.expire(&key, 30 * 60).await?;
    crate::app::workers::perform_async(
        redis,
        crate::app::workers::unfilter_notifications(),
        vec![
            serde_json::Value::from(request.account_id),
            serde_json::Value::from(request.from_account_id),
        ],
    )
    .await?;
    request.destroy(pool).await?;
    Ok(request.clone())
}
