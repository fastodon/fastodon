use chrono::{DateTime, Utc};
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::jobs;
use crate::app::lib::inline_renderer::Renderer;
use crate::app::serializers::ap_hydrate::{self, PayloadContext};
use crate::error::AppResult;
use crate::models::account::{self, AccountRow};

pub const MAX_ENQUEUED: usize = 10_000;

pub const MAX_ACCOUNT_DELETIONS_PER_JOB: i64 = 50;

const QUEUES: [&str; 4] = ["default", "push", "pull", "mailers"];

pub struct Context<'a> {
    pub pool: &'a PgPool,
    pub redis: &'a mut ConnectionManager,
    pub renderer: &'a Renderer,
    pub payloads: &'a PayloadContext<'a>,
    pub self_destruct: bool,
    pub local_domain: &'a str,
    pub now: DateTime<Utc>,
}

pub async fn perform(context: &mut Context<'_>) -> AppResult<()> {
    if !context.self_destruct {
        return Ok(());
    }
    if overwhelmed(context.redis).await? {
        return Ok(());
    }

    let inboxes = account::inboxes(context.pool).await?;

    let undeleted: Vec<i64> = sqlx::query_scalar(
        "SELECT id FROM accounts WHERE domain IS NULL AND requested_deletion_at IS NULL \
         ORDER BY id ASC LIMIT $1",
    )
    .bind(MAX_ACCOUNT_DELETIONS_PER_JOB)
    .fetch_all(context.pool)
    .await?;

    for account_id in undeleted {
        delete_account(context, account_id, &inboxes).await?;
    }

    if overwhelmed(context.redis).await? {
        return Ok(());
    }

    let pending: Vec<i64> = sqlx::query_scalar(
        "SELECT accounts.id FROM accounts \
         JOIN account_deletion_requests ON account_deletion_requests.account_id = accounts.id \
         WHERE accounts.domain IS NULL \
         ORDER BY accounts.id ASC LIMIT $1",
    )
    .bind(MAX_ACCOUNT_DELETIONS_PER_JOB)
    .fetch_all(context.pool)
    .await?;

    for account_id in pending {
        delete_account(context, account_id, &inboxes).await?;
    }

    Ok(())
}

async fn overwhelmed(redis: &mut ConnectionManager) -> AppResult<bool> {
    let mut enqueued = 0_usize;
    for queue in QUEUES {
        enqueued += jobs::queue_size(redis, queue).await?;
    }
    Ok(enqueued > MAX_ENQUEUED)
}

async fn delete_account(
    context: &mut Context<'_>,
    account_id: i64,
    inboxes: &[String],
) -> AppResult<()> {
    let Some(row) = account::find_by_id(context.pool, account_id).await? else {
        return Ok(());
    };

    let doc = ap_hydrate::delete_actor(context.renderer, &row).await?;
    let body = ap_hydrate::sign(
        context.pool,
        context.renderer,
        context.payloads,
        &doc,
        &row,
        true,
        None,
    )
    .await?;

    // We most probably don't need to send deletion notices to every server.
    let inboxes = match crate::models::account_reach_filter::AccountReachFilter::for_account(
        context.pool,
        row.id,
    )
    .await?
    {
        Some(mut filter) => {
            filter
                .filter_inboxes(context.pool, context.redis, inboxes.to_vec())
                .await?
        }
        None => inboxes.to_vec(),
    };

    super::super::activitypub::raw_distribution_worker::distribute(
        context.redis,
        &body,
        row.id,
        inboxes,
        &[],
        serde_json::json!({}),
    )
    .await?;

    mark_deleted(context.pool, context.redis, &row, context.now).await?;
    sqlx::query("DELETE FROM account_deletion_requests WHERE account_id = $1")
        .bind(row.id)
        .execute(context.pool)
        .await?;
    Ok(())
}

/// `account.update!(requested_deletion_at:)`, with the account's `after_update_commit` hooks.
async fn mark_deleted(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    row: &AccountRow,
    now: DateTime<Utc>,
) -> AppResult<()> {
    sqlx::query(
        "UPDATE accounts SET requested_deletion_at = $2, \
         updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1",
    )
    .bind(row.id)
    .bind(now.naive_utc())
    .execute(pool)
    .await?;
    row.updated(redis).await
}
