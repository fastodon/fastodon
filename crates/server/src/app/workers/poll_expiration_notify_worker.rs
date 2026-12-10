use chrono::{DateTime, Utc};
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::workers;
use crate::error::AppResult;
use crate::models::poll::PollRow;

pub const REQUEUE_DELAY_SECONDS: i64 = 5 * 60;

pub async fn perform(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    poll_id: i64,
    now: DateTime<Utc>,
) -> AppResult<()> {
    let poll = match PollRow::find_optional(pool, poll_id).await? {
        Some(poll) => poll,
        None => return Ok(()),
    };

    let Some(expires_at) = poll.expires_at else {
        return Ok(());
    };

    if expires_at.and_utc() > now {
        let delay = (expires_at.and_utc() + chrono::Duration::seconds(REQUEUE_DELAY_SECONDS) - now)
            .num_milliseconds() as f64
            / 1000.0;
        workers::perform_in(
            redis,
            workers::poll_expiration_notify(),
            delay,
            vec![serde_json::Value::from(poll.id)],
        )
        .await?;
        return Ok(());
    }

    if poll_is_local(pool, &poll).await? {
        notify_remote_voters_and_owner(redis, &poll).await?;
    }

    notify_local_voters(pool, redis, &poll).await
}

async fn poll_is_local(pool: &PgPool, poll: &PollRow) -> AppResult<bool> {
    Ok(crate::models::account::find(pool, poll.account_id)
        .await?
        .is_local())
}

async fn notify_remote_voters_and_owner(
    redis: &mut ConnectionManager,
    poll: &PollRow,
) -> AppResult<()> {
    let status_id = poll.status_id;

    workers::perform_async(
        redis,
        workers::activitypub_distribute_poll_update(),
        vec![serde_json::Value::from(status_id)],
    )
    .await?;

    workers::perform_async(
        redis,
        workers::local_notification(),
        vec![
            serde_json::Value::from(poll.account_id),
            serde_json::Value::from(poll.id),
            serde_json::Value::from("Poll"),
            serde_json::Value::from("poll"),
        ],
    )
    .await?;

    Ok(())
}

async fn notify_local_voters(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    poll: &PollRow,
) -> AppResult<()> {
    let account_ids: Vec<i64> = sqlx::query_scalar(
        "SELECT accounts.id FROM poll_votes \
         JOIN accounts ON accounts.id = poll_votes.account_id \
         WHERE poll_votes.poll_id = $1 AND accounts.domain IS NULL \
         GROUP BY accounts.id ORDER BY accounts.id ASC",
    )
    .bind(poll.id)
    .fetch_all(pool)
    .await?;

    if account_ids.is_empty() {
        return Ok(());
    }

    let args: Vec<Vec<serde_json::Value>> = account_ids
        .into_iter()
        .map(|account_id| {
            vec![
                serde_json::Value::from(account_id),
                serde_json::Value::from(poll.id),
                serde_json::Value::from("Poll"),
                serde_json::Value::from("poll"),
            ]
        })
        .collect();

    workers::perform_bulk(redis, workers::local_notification(), args).await?;
    Ok(())
}
