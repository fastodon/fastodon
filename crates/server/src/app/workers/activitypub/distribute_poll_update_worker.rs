use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::lib::inline_renderer::Renderer;
use crate::app::serializers::ap_hydrate::{self, PayloadContext};
use crate::error::AppResult;
use crate::models::account;
use crate::models::status::{StatusRow, Visibility};

pub async fn perform(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    context: &PayloadContext<'_>,
    status_id: i64,
    now: chrono::DateTime<chrono::Utc>,
) -> AppResult<()> {
    let Some(row) = StatusRow::find_by_id(pool, status_id).await? else {
        return Ok(());
    };
    if row.poll_id.is_none() {
        return Ok(());
    }

    let author = account::find(pool, row.account_id).await?;
    let doc = ap_hydrate::update_poll(pool, redis, renderer, &row, now).await?;
    let body = ap_hydrate::sign(pool, renderer, context, &doc, &author, true, None).await?;

    let mut inboxes = interacting_inboxes(pool, &row).await?;
    let visibility = row.decision().visibility;
    if visibility != Some(Visibility::Direct) {
        inboxes
            .extend(super::raw_distribution_worker::follower_inboxes(pool, row.account_id).await?);
    }
    inboxes.sort();
    inboxes.dedup();

    super::raw_distribution_worker::distribute(
        redis,
        &body,
        row.account_id,
        inboxes,
        &[],
        serde_json::json!({}),
    )
    .await?;

    if visibility == Some(Visibility::Public) {
        let relay_inboxes =
            crate::models::relay::Relay::inboxes_for_account(pool, row.account_id).await?;
        super::raw_distribution_worker::distribute(
            redis,
            &body,
            row.account_id,
            relay_inboxes,
            &[],
            serde_json::json!({}),
        )
        .await?;
    }

    Ok(())
}

async fn interacting_inboxes(pool: &PgPool, row: &StatusRow) -> AppResult<Vec<String>> {
    Ok(sqlx::query_scalar::<_, String>(
        "SELECT coalesce(nullif(accounts.shared_inbox_url, ''), accounts.inbox_url) \
         FROM accounts WHERE accounts.domain IS NOT NULL AND accounts.protocol = 1 \
           AND accounts.id IN ( \
             SELECT account_id FROM mentions WHERE status_id = $1 \
             UNION SELECT account_id FROM statuses WHERE reblog_of_id = $1 \
             UNION SELECT account_id FROM poll_votes WHERE poll_id = $2 \
           ) \
         ORDER BY 1",
    )
    .bind(row.id)
    .bind(row.poll_id)
    .fetch_all(pool)
    .await?)
}
