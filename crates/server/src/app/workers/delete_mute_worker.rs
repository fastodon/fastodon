use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::services::unmute_service;
use crate::error::AppResult;
use crate::models::account;
use crate::models::mute::{Mute, COLUMNS};

pub async fn perform(pool: &PgPool, redis: &mut ConnectionManager, mute_id: i64) -> AppResult<()> {
    let mute = sqlx::query_as::<_, Mute>(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM mutes WHERE id=$1"
    )))
    .bind(mute_id)
    .fetch_optional(pool)
    .await?;
    let Some(mute) = mute else {
        return Ok(());
    };
    if !mute.expired(chrono::Utc::now().timestamp_millis() as f64 / 1_000.0) {
        return Ok(());
    }
    let account = account::find(pool, mute.account_id).await?;
    unmute_service::call(pool, redis, &account, mute.target_account_id).await
}
