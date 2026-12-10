use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::lib::inline_renderer::Renderer;
use crate::app::serializers::ap_hydrate::{self, PayloadContext};
use crate::error::AppResult;

pub async fn perform(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    context: &PayloadContext<'_>,
    migration_id: i64,
) -> AppResult<()> {
    let Some((doc, account)) = ap_hydrate::move_account(pool, renderer, migration_id).await? else {
        return Ok(());
    };

    let body = ap_hydrate::sign(pool, renderer, context, &doc, &account, true, None).await?;

    let mut inboxes = super::raw_distribution_worker::follower_inboxes(pool, account.id).await?;
    inboxes.extend(blocked_by_inboxes(pool, account.id).await?);
    inboxes.sort();
    inboxes.dedup();

    super::raw_distribution_worker::distribute(
        redis,
        &body,
        account.id,
        inboxes,
        &[],
        serde_json::json!({}),
    )
    .await?;

    let relay_inboxes = crate::models::relay::Relay::inboxes_for_account(pool, account.id).await?;

    super::raw_distribution_worker::distribute(
        redis,
        &body,
        account.id,
        relay_inboxes,
        &[],
        serde_json::json!({}),
    )
    .await
}

async fn blocked_by_inboxes(pool: &PgPool, account_id: i64) -> AppResult<Vec<String>> {
    let urls = sqlx::query_scalar::<_, String>(
        "SELECT coalesce(nullif(accounts.shared_inbox_url, ''), accounts.inbox_url) \
                AS preferred_inbox_url \
         FROM accounts INNER JOIN blocks ON blocks.account_id = accounts.id \
         WHERE blocks.target_account_id = $1 AND accounts.protocol = 1 \
         GROUP BY preferred_inbox_url",
    )
    .bind(account_id)
    .fetch_all(pool)
    .await?;
    crate::models::account::keep_available_inboxes(pool, urls).await
}
