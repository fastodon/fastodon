use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::error::AppResult;
use crate::models::notification_request::NotificationRequest;

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    request: &NotificationRequest,
) -> AppResult<NotificationRequest> {
    crate::app::workers::perform_async(
        redis,
        crate::app::workers::filtered_notification_cleanup(),
        vec![
            serde_json::Value::from(request.account_id),
            serde_json::Value::from(request.from_account_id),
        ],
    )
    .await?;
    request.destroy(pool).await?;
    Ok(request.clone())
}
