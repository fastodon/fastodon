use redis::aio::ConnectionManager;
use redis::AsyncCommands;
use sqlx::PgPool;

use crate::app::lib::feed_manager::push_update_message;
use crate::app::lib::inline_renderer::Renderer;
use crate::error::{AppError, AppResult};

pub async fn perform(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    account_id: i64,
    status_id: i64,
    timeline_id: Option<&str>,
    update: bool,
) -> AppResult<()> {
    let payload = match crate::app::lib::status_cache_hydrator::hydrate(
        pool,
        redis,
        renderer,
        status_id,
        account_id,
        false,
        chrono::Utc::now(),
    )
    .await
    {
        Ok(payload) => payload,
        Err(AppError::NotFound) | Err(AppError::Db(sqlx::Error::RowNotFound)) => return Ok(()),
        Err(error) => return Err(error),
    };
    let channel = timeline_id
        .map(str::to_owned)
        .unwrap_or_else(|| format!("timeline:{account_id}"));
    let _: usize = redis
        .publish(channel, push_update_message(&payload, update))
        .await?;
    Ok(())
}
