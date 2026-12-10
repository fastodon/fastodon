use chrono::{DateTime, Utc};
use redis::aio::ConnectionManager;
use redis::AsyncCommands;
use sqlx::PgPool;

use crate::app::jobs;
use crate::app::services::account_statuses_cleanup_service;
use crate::error::AppResult;
use crate::models::account_statuses_cleanup_policy::CleanupPolicyRow;

pub const MAX_BUDGET: i64 = 300;

pub const PER_ACCOUNT_BUDGET: i64 = 5;

pub const PER_THREAD_BUDGET: i64 = 5;

pub const LAST_POLICY_KEY: &str = "account_statuses_cleanup_scheduler:last_policy_id";

const LAST_POLICY_TTL_SECONDS: i64 = 60 * 60;

pub const LOAD_LATENCY_THRESHOLDS: [(&str, f64); 3] =
    [("default", 5.0), ("push", 10.0), ("pull", 300.0)];

pub fn compute_budget(push_threads: i64) -> i64 {
    (PER_THREAD_BUDGET * push_threads).min(MAX_BUDGET)
}

pub async fn under_load(redis: &mut ConnectionManager, now: DateTime<Utc>) -> AppResult<bool> {
    for (queue, threshold) in LOAD_LATENCY_THRESHOLDS {
        if jobs::queue_latency_seconds(redis, queue, now).await? > threshold {
            return Ok(true);
        }
    }
    Ok(false)
}

pub async fn perform(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    push_threads: i64,
    now: DateTime<Utc>,
) -> AppResult<()> {
    if under_load(redis, now).await? {
        return Ok(());
    }

    let mut budget = compute_budget(push_threads);
    let stored: Option<String> = redis.get(LAST_POLICY_KEY).await?;
    let first_policy_id = stored
        .as_deref()
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or(0);

    let mut first_iteration = true;
    let mut full_iteration = true;
    let mut affected: Vec<i64> = Vec::new();

    loop {
        let mut processed = 0_i64;

        for policy in cleanup_policies(
            pool,
            first_policy_id,
            &affected,
            first_iteration,
            full_iteration,
        )
        .await?
        {
            let deleted = account_statuses_cleanup_service::call(
                pool,
                redis,
                &policy,
                budget.min(PER_ACCOUNT_BUDGET),
                now,
            )
            .await?;
            budget -= deleted;

            if deleted != 0 {
                processed += 1;
                if full_iteration {
                    affected.push(policy.id);
                }
            }

            if !first_iteration && policy.id >= first_policy_id {
                full_iteration = false;
            }

            if budget == 0 {
                let _: () = redis
                    .set_ex(
                        LAST_POLICY_KEY,
                        policy.id.to_string(),
                        LAST_POLICY_TTL_SECONDS as u64,
                    )
                    .await?;
                break;
            }
        }

        if budget == 0 || (processed == 0 && !full_iteration) {
            return Ok(());
        }

        if !first_iteration {
            full_iteration = false;
        }
        first_iteration = false;
    }
}

async fn cleanup_policies(
    pool: &PgPool,
    first_policy_id: i64,
    affected: &[i64],
    first_iteration: bool,
    full_iteration: bool,
) -> AppResult<Vec<CleanupPolicyRow>> {
    let (predicate, bind_affected) = if full_iteration {
        if first_iteration {
            ("enabled = TRUE AND id >= $1", false)
        } else {
            ("enabled = TRUE AND (id <= $1 OR id = ANY($2))", true)
        }
    } else {
        ("enabled = TRUE AND id = ANY($2)", true)
    };

    let sql = format!(
        "SELECT id, account_id, created_at, enabled, keep_direct, keep_media, keep_pinned, \
                keep_polls, keep_self_bookmark, keep_self_fav, min_favs, min_reblogs, \
                min_status_age, updated_at \
         FROM account_statuses_cleanup_policies WHERE {predicate} ORDER BY id ASC"
    );

    let mut query =
        sqlx::query_as::<_, CleanupPolicyRow>(sqlx::AssertSqlSafe(&*sql)).bind(first_policy_id);
    if bind_affected {
        query = query.bind(affected.to_vec());
    }
    Ok(query.fetch_all(pool).await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_budget_is_capped_by_the_global_maximum() {
        assert_eq!(compute_budget(4), 20);
        assert_eq!(compute_budget(1_000), MAX_BUDGET);
        assert_eq!(compute_budget(0), 0);
    }
}
