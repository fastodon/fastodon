use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::lib::inline_renderer::Renderer;
use crate::app::services::fan_out_on_write_service::{self, Options};
use crate::error::AppResult;
use crate::models::concerns::lockable;
use crate::models::status::StatusRow;

pub async fn perform(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    status_id: i64,
    options: &Options,
) -> AppResult<()> {
    let mut worker_redis = redis.clone();
    let result = lockable::with_redis_lock(
        redis,
        &format!("distribute:{status_id}"),
        lockable::DEFAULT_AUTORELEASE,
        true,
        crate::vendor::secure_random::uuid(),
        || async {
            // `Status.find` under the lock: a status removed meanwhile is discarded, and not found.
            let Some(status) = StatusRow::find_kept(pool, status_id).await? else {
                return Ok(());
            };
            fan_out_on_write_service::call(
                pool,
                &mut worker_redis,
                renderer,
                &status,
                options,
                chrono::Utc::now(),
            )
            .await
        },
    )
    .await?;
    result.unwrap_or(Ok(()))
}
