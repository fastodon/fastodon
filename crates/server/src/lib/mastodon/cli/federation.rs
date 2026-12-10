use redis::aio::ConnectionManager;
use redis::AsyncCommands;
use sqlx::PgPool;

use crate::app::helpers::self_destruct_helper;
use crate::error::AppError;

pub const WARNING: &str = "This operation WILL NOT be reversible.\nWhile the data won't be erased locally, the server will be in a BROKEN STATE afterwards.\nThe deletion process itself may take a long time, and will be handled by Sidekiq, so do not shut it down until it has finished (you will be able to re-run this command to see the state of the self-destruct process).\n";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    PendingAccounts(i64),
    Enqueued,
    Retrying,
    Complete,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct QueueState {
    pub enqueued: usize,
    pub retrying: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Domains do not match. Stopping self-destruct initiation.")]
    DomainMismatch,
    #[error("Operation cancelled. Self-destruct will not begin.")]
    Cancelled,
    #[error("LOCAL_DOMAIN is not configured")]
    MissingLocalDomain,
    #[error("SECRET_KEY_BASE is not configured")]
    MissingSecretKeyBase,
    #[error(transparent)]
    Application(#[from] AppError),
    #[error(transparent)]
    Redis(#[from] redis::RedisError),
    #[error(transparent)]
    Verifier(#[from] crate::vendor::message_verifier::Error),
}

pub fn enabled(value: Option<&str>, domain: &str, secret: &str) -> Result<bool, Error> {
    Ok(self_destruct_helper::self_destruct(value, domain, secret)?)
}

pub fn self_destruct_value(domain: &str, secret: &str) -> String {
    self_destruct_helper::verifier(secret).generate_string(domain)
}

pub async fn pending_accounts(pool: &PgPool) -> Result<i64, Error> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM accounts WHERE domain IS NULL AND \
         (suspended_at IS NULL OR EXISTS (SELECT 1 FROM account_deletion_requests \
          WHERE account_deletion_requests.account_id=accounts.id))",
    )
    .fetch_one(pool)
    .await
    .map_err(AppError::from)?)
}

async fn legacy_enqueued(
    redis: &mut ConnectionManager,
    queues_key: &str,
) -> Result<usize, redis::RedisError> {
    let queues: Vec<String> = redis.smembers(queues_key).await?;
    let mut total = 0_usize;
    for queue in queues {
        total = total.saturating_add(redis.llen::<_, usize>(format!("queue:{queue}")).await?);
    }
    Ok(total)
}

pub async fn queue_state(
    redis: &mut ConnectionManager,
    legacy_queues_key: &str,
    legacy_retry_key: &str,
) -> Result<QueueState, redis::RedisError> {
    Ok(QueueState {
        enqueued: legacy_enqueued(redis, legacy_queues_key).await?,
        retrying: redis.zcard::<_, usize>(legacy_retry_key).await? > 0,
    })
}

pub fn classify(pending: i64, queues: QueueState) -> Status {
    if pending > 0 {
        Status::PendingAccounts(pending)
    } else if queues.enqueued > 0 {
        Status::Enqueued
    } else if queues.retrying {
        Status::Retrying
    } else {
        Status::Complete
    }
}

pub async fn status(pool: &PgPool, redis: &mut ConnectionManager) -> Result<Status, Error> {
    let pending = pending_accounts(pool).await?;
    let mut queue_redis = crate::config::redis::sidekiq_connection(redis).await?;
    let queues = queue_state(&mut queue_redis, "queues", "retry").await?;
    Ok(classify(pending, queues))
}

pub fn status_output(status: Status) -> String {
    let detail = match status {
        Status::PendingAccounts(count) => format!("{count} accounts are still pending deletion."),
        Status::Enqueued => "Deletion notices are still being processed".to_owned(),
        Status::Retrying => "At least one delivery attempt for each deletion notice has been made, but some have failed and are scheduled for retry".to_owned(),
        Status::Complete => "Every deletion notice has been sent! You can safely delete all data and decomission your servers!".to_owned(),
    };
    format!("Self-destruct mode is already enabled for this Mastodon server\n{detail}\n")
}

pub fn instructions(value: &str) -> String {
    format!(
        "To switch Mastodon to self-destruct mode, add the following variable to your evironment (e.g. by adding a line to your `.env.production`) and restart all Mastodon processes:\n  SELF_DESTRUCT={value}\nYou can re-run this command to see the state of the self-destruct process.\n"
    )
}
