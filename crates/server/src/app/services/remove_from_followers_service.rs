use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::serializers::ap_serializer::{self, Ctx};
use crate::app::workers;
use crate::error::AppResult;
use crate::models::account::{self, AccountRow};
use crate::models::follow::{Follow, COLUMNS};

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    source: &AccountRow,
    target_account_ids: &[i64],
    context: &Ctx,
) -> AppResult<()> {
    if target_account_ids.is_empty() {
        return Ok(());
    }
    let follows = sqlx::query_as::<_, Follow>(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM follows \
         WHERE target_account_id = $1 AND account_id = ANY($2) ORDER BY id ASC"
    )))
    .bind(source.id)
    .bind(target_account_ids)
    .fetch_all(pool)
    .await?;
    remove(pool, redis, source, follows, context).await
}

pub(crate) async fn remove(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    source: &AccountRow,
    follows: Vec<Follow>,
    context: &Ctx,
) -> AppResult<()> {
    let follower_ids: Vec<i64> = follows.iter().map(|follow| follow.account_id).collect();
    let followers = account::find_many(pool, &follower_ids).await?;
    for (follow, follower) in follows.into_iter().zip(followers) {
        follow.destroy(pool, redis).await?;
        if source.is_local() && !follower.is_local() && follower.is_activitypub() {
            let payload = crate::app::serializers::ap_hydrate::relation_payload(
                context,
                &follower,
                source,
                follow.id,
                follow.uri.clone(),
                ap_serializer::reject_follow,
            );
            workers::perform_async(
                redis,
                workers::activitypub_delivery(),
                vec![
                    serde_json::json!(payload),
                    serde_json::json!(follow.target_account_id),
                    serde_json::json!(follower.inbox_url),
                ],
            )
            .await?;
        }
    }
    Ok(())
}
