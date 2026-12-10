use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::serializers::ap_serializer::Ctx;
use crate::app::services::remove_from_followers_service;
use crate::error::AppResult;
use crate::models::account::AccountRow;
use crate::models::follow::{Follow, COLUMNS};

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    source: &AccountRow,
    target_domains: &[String],
    context: &Ctx,
) -> AppResult<()> {
    if target_domains.is_empty() {
        return Ok(());
    }
    let follows = sqlx::query_as::<_, Follow>(sqlx::AssertSqlSafe(format!(
        "SELECT {} FROM follows \
         INNER JOIN accounts ON accounts.id = follows.account_id \
         WHERE follows.target_account_id = $1 AND accounts.domain = ANY($2) \
         ORDER BY follows.id ASC",
        COLUMNS
            .split(", ")
            .map(|column| format!("follows.{column}"))
            .collect::<Vec<_>>()
            .join(", ")
    )))
    .bind(source.id)
    .bind(target_domains)
    .fetch_all(pool)
    .await?;
    remove_from_followers_service::remove(pool, redis, source, follows, context).await
}
