use chrono::{DateTime, Utc};
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::workers;
use crate::error::AppResult;

pub const UNCONFIRMED_ACCOUNTS_MAX_AGE_DAYS: i64 = 7;

pub const DISCARDED_STATUSES_MAX_AGE_DAYS: i64 = 30;

const BATCH_SIZE: i64 = 1_000;

pub async fn perform(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    now: DateTime<Utc>,
) -> AppResult<()> {
    clean_unconfirmed_accounts(pool, now).await?;
    clean_discarded_statuses(pool, redis, now).await?;
    clean_unconfirmed_email_subscriptions(pool, now).await
}

async fn clean_unconfirmed_accounts(pool: &PgPool, now: DateTime<Utc>) -> AppResult<()> {
    let cutoff = (now - chrono::Duration::days(UNCONFIRMED_ACCOUNTS_MAX_AGE_DAYS)).naive_utc();

    loop {
        let batch: Vec<(i64, i64)> = sqlx::query_as(
            "SELECT id, account_id FROM users \
             WHERE confirmed_at IS NULL AND confirmation_sent_at <= $1 \
             ORDER BY id ASC LIMIT $2",
        )
        .bind(cutoff)
        .bind(BATCH_SIZE)
        .fetch_all(pool)
        .await?;

        if batch.is_empty() {
            return Ok(());
        }

        let user_ids: Vec<i64> = batch.iter().map(|(id, _)| *id).collect();
        let account_ids: Vec<i64> = batch.iter().map(|(_, account_id)| *account_id).collect();

        let mut transaction = pool.begin().await?;
        sqlx::query("DELETE FROM account_moderation_notes WHERE target_account_id = ANY($1)")
            .bind(&account_ids)
            .execute(&mut *transaction)
            .await?;
        sqlx::query("DELETE FROM webauthn_credentials WHERE user_id = ANY($1)")
            .bind(&user_ids)
            .execute(&mut *transaction)
            .await?;
        sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
            .bind(&account_ids)
            .execute(&mut *transaction)
            .await?;
        sqlx::query("DELETE FROM users WHERE id = ANY($1)")
            .bind(&user_ids)
            .execute(&mut *transaction)
            .await?;
        transaction.commit().await?;
    }
}

async fn clean_discarded_statuses(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    now: DateTime<Utc>,
) -> AppResult<()> {
    let cutoff = (now - chrono::Duration::days(DISCARDED_STATUSES_MAX_AGE_DAYS)).naive_utc();

    let mut after_id = 0_i64;
    loop {
        let ids: Vec<i64> = sqlx::query_scalar(
            "SELECT id FROM statuses \
             WHERE deleted_at IS NOT NULL AND deleted_at <= $1 AND id > $2 \
             ORDER BY id ASC LIMIT $3",
        )
        .bind(cutoff)
        .bind(after_id)
        .bind(BATCH_SIZE)
        .fetch_all(pool)
        .await?;

        if ids.is_empty() {
            return Ok(());
        }
        after_id = ids[ids.len() - 1];

        let args: Vec<Vec<serde_json::Value>> = ids
            .iter()
            .map(|id| {
                vec![
                    serde_json::Value::from(*id),
                    serde_json::json!({ "immediate": true, "skip_streaming": true }),
                ]
            })
            .collect();
        workers::perform_bulk(redis, workers::removal(), args).await?;
    }
}

async fn clean_unconfirmed_email_subscriptions(pool: &PgPool, now: DateTime<Utc>) -> AppResult<()> {
    let cutoff = (now - chrono::Duration::days(UNCONFIRMED_ACCOUNTS_MAX_AGE_DAYS)).naive_utc();

    loop {
        let deleted = sqlx::query(
            "DELETE FROM email_subscriptions WHERE id IN \
             (SELECT id FROM email_subscriptions \
              WHERE confirmed_at IS NULL AND created_at <= $1 ORDER BY id ASC LIMIT $2)",
        )
        .bind(cutoff)
        .bind(BATCH_SIZE)
        .execute(pool)
        .await?
        .rows_affected();

        if deleted == 0 {
            return Ok(());
        }
    }
}
