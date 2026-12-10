//! `Admin::ServerCheck::SidekiqProcessRunner`.
//!
//! Upstream lists the queues no Sidekiq process serves. The port's native worker serves every
//! queue, so its heartbeat stands for `Sidekiq::ProcessSet`: with no live worker, every queue is
//! missing.

use serde_json::Value;

use super::result::CheckResult;
use super::runner::Context;

/// `SIDEKIQ_QUEUES`.
pub const SIDEKIQ_QUEUES: [&str; 7] = [
    "default",
    "push",
    "mailers",
    "pull",
    "scheduler",
    "ingress",
    "fasp",
];

pub async fn run(context: &Context<'_>) -> Result<CheckResult, String> {
    let mut redis = crate::config::redis::connect_with(&context.config.worker_redis)
        .await
        .map_err(|error| error.to_string())?;
    let alive = worker_alive(&mut redis)
        .await
        .map_err(|error| error.to_string())?;
    Ok(result(if alive { &[] } else { &SIDEKIQ_QUEUES }))
}

pub async fn worker_alive(
    redis: &mut redis::aio::ConnectionManager,
) -> Result<bool, redis::RedisError> {
    redis::cmd("EXISTS")
        .arg(crate::app::workers::native_worker::HEARTBEAT_KEY)
        .query_async(redis)
        .await
}

/// `missing_queues.empty? ? ok : pending(data: { missing_queues:, missing_queues_str: })`.
pub fn result(missing_queues: &[&str]) -> CheckResult {
    if missing_queues.is_empty() {
        return CheckResult::ok();
    }
    CheckResult::pending().data([
        (
            "missing_queues",
            Value::Array(
                missing_queues
                    .iter()
                    .map(|queue| Value::String((*queue).to_owned()))
                    .collect(),
            ),
        ),
        (
            "missing_queues_str",
            Value::String(missing_queues.join(", ")),
        ),
    ])
}
