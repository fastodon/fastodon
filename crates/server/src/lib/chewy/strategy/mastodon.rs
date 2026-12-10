use redis::aio::ConnectionManager;

use crate::app::chewy::Index;
use crate::error::AppResult;

pub async fn update(
    redis: &mut ConnectionManager,
    enabled: bool,
    index: Index,
    ids: &[i64],
) -> AppResult<usize> {
    if !enabled || ids.is_empty() {
        return Ok(0);
    }
    Ok(redis::cmd("SADD")
        .arg(index.queue_key())
        .arg(ids)
        .query_async(redis)
        .await?)
}
