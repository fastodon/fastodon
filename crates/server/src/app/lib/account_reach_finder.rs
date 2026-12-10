use std::collections::HashSet;

use chrono::{Duration, NaiveDateTime, Utc};
use sqlx::PgPool;

use crate::error::{AppError, AppResult};
use crate::support::mastodon::snowflake::id_at_seconds;

const RECENT_LIMIT: usize = 2_000;
const STATUS_LIMIT: i64 = 200;

pub async fn find_inboxes(pool: &PgPool, account_id: i64) -> AppResult<Vec<String>> {
    find_inboxes_at(pool, account_id, Utc::now().naive_utc()).await
}

pub async fn find_inboxes_at(
    pool: &PgPool,
    account_id: i64,
    now: NaiveDateTime,
) -> AppResult<Vec<String>> {
    let suspension: (Option<NaiveDateTime>, Option<i32>) =
        sqlx::query_as("SELECT suspended_at,suspension_origin FROM accounts WHERE id=$1")
            .bind(account_id)
            .fetch_one(pool)
            .await?;
    let cutoff = recent_date_cutoff(account_id, suspension.0, suspension.1, now);
    let oldest_status_id = id_at_seconds(cutoff.and_utc().timestamp());

    let followers = sqlx::query_scalar("SELECT account_id FROM follows WHERE target_account_id=$1")
        .bind(account_id)
        .fetch_all(pool)
        .await?;
    let reporters = sqlx::query_scalar("SELECT account_id FROM reports WHERE target_account_id=$1")
        .bind(account_id)
        .fetch_all(pool)
        .await?;
    let mentioned = sqlx::query_scalar(
        "SELECT DISTINCT mentions.account_id FROM mentions \
         WHERE mentions.status_id IN (\
           SELECT statuses.id FROM statuses \
           WHERE statuses.account_id=$1 AND statuses.deleted_at IS NULL \
             AND statuses.id >= $2 \
           ORDER BY statuses.id DESC LIMIT $3\
         )",
    )
    .bind(account_id)
    .bind(oldest_status_id)
    .bind(STATUS_LIMIT)
    .fetch_all(pool)
    .await?;
    let followed = sqlx::query_scalar(
        "SELECT target_account_id FROM follows \
         WHERE account_id=$1 AND created_at >= $2",
    )
    .bind(account_id)
    .bind(cutoff)
    .fetch_all(pool)
    .await?;
    let requested = sqlx::query_scalar(
        "SELECT target_account_id FROM follow_requests \
         WHERE account_id=$1 AND created_at >= $2",
    )
    .bind(account_id)
    .bind(cutoff)
    .fetch_all(pool)
    .await?;

    let mut result = Vec::new();
    result.extend(account_inboxes(pool, &followers).await?);
    result.extend(account_inboxes(pool, &reporters).await?);
    result.extend(
        account_inboxes(pool, &mentioned)
            .await?
            .into_iter()
            .take(RECENT_LIMIT),
    );
    result.extend(
        account_inboxes(pool, &followed)
            .await?
            .into_iter()
            .take(RECENT_LIMIT),
    );
    result.extend(
        account_inboxes(pool, &requested)
            .await?
            .into_iter()
            .take(RECENT_LIMIT),
    );
    result.extend(crate::models::relay::Relay::inboxes_for_account(pool, account_id).await?);
    Ok(deduplicate(result))
}

fn recent_date_cutoff(
    account_id: i64,
    suspended_at: Option<NaiveDateTime>,
    suspension_origin: Option<i32>,
    now: NaiveDateTime,
) -> NaiveDateTime {
    if account_id != -99 && suspension_origin == Some(0) {
        if let Some(suspended_at) = suspended_at {
            return suspended_at - Duration::days(2);
        }
    }
    now - Duration::days(2)
}

pub(super) async fn account_inboxes(pool: &PgPool, account_ids: &[i64]) -> AppResult<Vec<String>> {
    if account_ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut urls: Vec<String> = sqlx::query_scalar(
        "SELECT coalesce(nullif(shared_inbox_url,''),inbox_url) AS preferred_inbox_url \
         FROM accounts WHERE id=ANY($1) AND protocol=1 GROUP BY preferred_inbox_url",
    )
    .bind(account_ids)
    .fetch_all(pool)
    .await?;
    let refs = urls.iter().map(String::as_str).collect::<Vec<_>>();
    let kept = crate::app::lib::delivery_failure_tracker::without_unavailable_from_db(pool, &refs)
        .await
        .map_err(|error| match error {
            crate::app::lib::delivery_failure_tracker::Error::Database(error) => {
                AppError::Db(error)
            }
            crate::app::lib::delivery_failure_tracker::Error::Redis(error) => {
                AppError::Redis(error)
            }
            other => AppError::Validation(other.to_string()),
        })?;
    let allowed = kept.into_iter().map(str::to_owned).collect::<HashSet<_>>();
    urls.retain(|url| allowed.contains(url.as_str()));
    Ok(urls)
}

pub(super) fn deduplicate(urls: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    urls.into_iter()
        .filter(|url| seen.insert(url.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suspended_local_accounts_use_the_suspension_time() {
        let now = NaiveDateTime::parse_from_str("2026-07-29 12:00:00", "%F %T").unwrap();
        let suspended = NaiveDateTime::parse_from_str("2026-07-20 03:04:05", "%F %T").unwrap();
        assert_eq!(
            recent_date_cutoff(1, Some(suspended), Some(0), now),
            suspended - Duration::days(2)
        );
        assert_eq!(
            recent_date_cutoff(1, Some(suspended), Some(1), now),
            now - Duration::days(2)
        );
        assert_eq!(
            recent_date_cutoff(-99, Some(suspended), Some(0), now),
            now - Duration::days(2)
        );
    }

    #[test]
    fn inbox_order_is_deduplicated_by_first_occurrence() {
        assert_eq!(
            deduplicate(vec!["a".into(), "b".into(), "a".into(), "c".into()]),
            ["a", "b", "c"]
        );
    }
}
