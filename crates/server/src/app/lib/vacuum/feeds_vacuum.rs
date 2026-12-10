use redis::aio::ConnectionManager;
use sqlx::PgPool;

use super::BATCH_SIZE;
use crate::error::AppResult;

pub async fn inactive_user_account_ids(pool: &PgPool, days: i64) -> AppResult<Vec<i64>> {
    Ok(sqlx::query_scalar(
        "SELECT users.account_id FROM users \
         WHERE users.confirmed_at IS NOT NULL \
           AND users.current_sign_in_at < now() - make_interval(days => $1::int) \
         ORDER BY users.id",
    )
    .bind(days as i32)
    .fetch_all(pool)
    .await?)
}

pub async fn inactive_list_ids(pool: &PgPool, days: i64) -> AppResult<Vec<i64>> {
    Ok(sqlx::query_scalar(
        "SELECT lists.id FROM lists \
         WHERE lists.account_id IN (\
           SELECT users.account_id FROM users \
           WHERE users.confirmed_at IS NOT NULL \
             AND users.current_sign_in_at < now() - make_interval(days => $1::int)\
         ) \
         ORDER BY lists.id",
    )
    .bind(days as i32)
    .fetch_all(pool)
    .await?)
}

pub async fn perform(pool: &PgPool, redis: &mut ConnectionManager) -> AppResult<()> {
    let days = crate::models::user::active_duration_days();

    for batch in inactive_user_account_ids(pool, days)
        .await?
        .chunks(BATCH_SIZE as usize)
    {
        crate::app::lib::feed_manager::clean_feeds(redis, "home", batch).await?;
    }

    for batch in inactive_list_ids(pool, days)
        .await?
        .chunks(BATCH_SIZE as usize)
    {
        crate::app::lib::feed_manager::clean_feeds(redis, "list", batch).await?;
    }

    Ok(())
}
