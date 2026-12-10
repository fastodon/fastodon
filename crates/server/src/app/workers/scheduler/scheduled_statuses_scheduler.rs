use chrono::{DateTime, NaiveDateTime, Utc};
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::workers;
use crate::error::AppResult;
use crate::models::scheduled_status::MINIMUM_OFFSET_SECONDS;

pub fn time_due_at(now: DateTime<Utc>) -> NaiveDateTime {
    (now + chrono::Duration::seconds(MINIMUM_OFFSET_SECONDS)).naive_utc()
}

pub async fn perform(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    now: DateTime<Utc>,
) -> AppResult<()> {
    publish_scheduled_statuses(pool, redis, now).await?;
    publish_scheduled_announcements(pool, redis, now).await?;
    unpublish_expired_announcements(pool, now).await
}

async fn publish_scheduled_statuses(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    now: DateTime<Utc>,
) -> AppResult<()> {
    let rows: Vec<(i64, NaiveDateTime)> = sqlx::query_as(
        "SELECT id, scheduled_at FROM scheduled_statuses WHERE scheduled_at <= $1 ORDER BY id ASC",
    )
    .bind(time_due_at(now))
    .fetch_all(pool)
    .await?;

    for (id, scheduled_at) in rows {
        workers::perform_in(
            redis,
            workers::publish_scheduled_status(),
            delay_until(scheduled_at, now),
            vec![serde_json::Value::from(id)],
        )
        .await?;
    }

    Ok(())
}

async fn publish_scheduled_announcements(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    now: DateTime<Utc>,
) -> AppResult<()> {
    let rows: Vec<(i64, NaiveDateTime)> = sqlx::query_as(
        "SELECT id, scheduled_at FROM announcements \
         WHERE published = FALSE AND scheduled_at IS NOT NULL AND scheduled_at <= $1 \
         ORDER BY id ASC",
    )
    .bind(time_due_at(now))
    .fetch_all(pool)
    .await?;

    for (id, scheduled_at) in rows {
        workers::perform_in(
            redis,
            workers::publish_scheduled_announcement(),
            delay_until(scheduled_at, now),
            vec![serde_json::Value::from(id)],
        )
        .await?;
    }

    Ok(())
}

async fn unpublish_expired_announcements(pool: &PgPool, now: DateTime<Utc>) -> AppResult<()> {
    sqlx::query(
        "UPDATE announcements SET published = FALSE, scheduled_at = NULL \
         WHERE published = TRUE AND ends_at IS NOT NULL AND ends_at <= $1",
    )
    .bind(now.naive_utc())
    .execute(pool)
    .await?;
    Ok(())
}

fn delay_until(scheduled_at: NaiveDateTime, now: DateTime<Utc>) -> f64 {
    (scheduled_at.and_utc() - now).num_milliseconds() as f64 / 1000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_due_window_reaches_the_minimum_scheduling_offset_into_the_future() {
        let now = DateTime::from_timestamp(1_700_000_000, 0).expect("valid");
        assert_eq!(
            time_due_at(now),
            (now + chrono::Duration::seconds(300)).naive_utc()
        );
    }

    #[test]
    fn an_already_due_row_is_enqueued_with_a_non_positive_delay() {
        let now = DateTime::from_timestamp(1_700_000_000, 0).expect("valid");
        let past = (now - chrono::Duration::seconds(60)).naive_utc();
        assert_eq!(delay_until(past, now), -60.0);
    }
}
