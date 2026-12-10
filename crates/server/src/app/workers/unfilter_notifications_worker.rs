use redis::aio::ConnectionManager;
use redis::AsyncCommands;
use sqlx::PgPool;

use crate::error::AppResult;
use crate::models::account_conversation::AccountConversation;
use crate::models::status::Visibility;

pub async fn perform(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    account_id: i64,
    from_account_id: i64,
) -> AppResult<()> {
    let accounts_exist: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM accounts WHERE id = $1) \
            AND EXISTS(SELECT 1 FROM accounts WHERE id = $2)",
    )
    .bind(account_id)
    .bind(from_account_id)
    .fetch_one(pool)
    .await?;
    if !accounts_exist {
        return Ok(());
    }

    let status_ids: Vec<i64> = sqlx::query_scalar(
        "SELECT statuses.id FROM notifications \
         JOIN mentions ON mentions.id = notifications.activity_id \
                      AND notifications.activity_type = 'Mention' \
         JOIN statuses ON statuses.id = mentions.status_id \
         WHERE notifications.account_id = $1 \
           AND notifications.from_account_id = $2 \
           AND notifications.filtered = TRUE \
           AND notifications.type = 'mention' \
           AND statuses.visibility = $3 \
         ORDER BY notifications.id DESC",
    )
    .bind(account_id)
    .bind(from_account_id)
    .bind(Visibility::Direct.as_i32())
    .fetch_all(pool)
    .await?;
    for status_id in status_ids {
        AccountConversation::add_status(pool, redis, account_id, status_id).await?;
    }

    sqlx::query(
        "UPDATE notifications SET filtered = FALSE \
         WHERE account_id = $1 AND from_account_id = $2 AND filtered = TRUE",
    )
    .bind(account_id)
    .bind(from_account_id)
    .execute(pool)
    .await?;

    let value: i64 = redis
        .decr(format!("notification_unfilter_jobs:{account_id}"), 1)
        .await?;
    if value <= 0 {
        let timeline: bool = redis
            .exists(format!("subscribed:timeline:{account_id}"))
            .await?;
        let notifications: bool = redis
            .exists(format!("subscribed:timeline:{account_id}:notifications"))
            .await?;
        if timeline || notifications {
            let payload = serde_json::json!({
                "event": "notifications_merged",
                "payload": "1"
            })
            .to_string();
            let _: usize = redis
                .publish(format!("timeline:{account_id}:notifications"), payload)
                .await?;
        }
    }
    Ok(())
}
