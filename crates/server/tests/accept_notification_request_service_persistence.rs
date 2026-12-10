use std::time::Duration;

use crate::support::jobs::stream_job_payloads;
use futures_util::StreamExt;
use mastodon::app::services::accept_notification_request_service;
use mastodon::app::workers::unfilter_notifications_worker;
use mastodon::models::notification_request::NotificationRequest;
use redis::AsyncCommands;
use sqlx::PgPool;

const RECIPIENT: i64 = 9_679_300_001;
const AUTHOR: i64 = 9_679_300_002;
const CONVERSATION: i64 = 9_679_300_003;
const DIRECT_STATUS: i64 = 9_679_300_004;
const PUBLIC_STATUS: i64 = 9_679_300_005;
const DIRECT_MENTION: i64 = 9_679_300_006;
const PUBLIC_MENTION: i64 = 9_679_300_007;

async fn connect() -> Option<(PgPool, redis::Client, redis::aio::ConnectionManager)> {
    let pool = crate::support::db::pg().await?;
    let client = crate::support::db::redis_client("TEST_REDIS_URL", "redis://127.0.0.1:6379")?;
    let redis = redis::aio::ConnectionManager::new(client.clone())
        .await
        .ok()?;
    Some((pool, client, redis))
}

async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM account_conversations WHERE account_id = $1")
        .bind(RECIPIENT)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM notification_permissions WHERE account_id = $1")
        .bind(RECIPIENT)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM notification_requests WHERE account_id = $1")
        .bind(RECIPIENT)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM notifications WHERE account_id = $1")
        .bind(RECIPIENT)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM mentions WHERE id = ANY($1)")
        .bind([DIRECT_MENTION, PUBLIC_MENTION])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM statuses WHERE id = ANY($1)")
        .bind([DIRECT_STATUS, PUBLIC_STATUS])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM conversations WHERE id = $1")
        .bind(CONVERSATION)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind([RECIPIENT, AUTHOR])
        .execute(pool)
        .await;
}

#[tokio::test]
async fn accept_creates_permission_and_worker_restores_notifications_and_direct_conversation() {
    let Some((pool, client, mut redis)) = connect().await else {
        return;
    };
    cleanup(&pool).await;
    let _: i64 = redis
        .del(&[
            format!("notification_unfilter_jobs:{RECIPIENT}"),
            format!("subscribed:timeline:{RECIPIENT}"),
            format!("subscribed:timeline:{RECIPIENT}:notifications"),
        ])
        .await
        .unwrap();

    sqlx::query(
        "INSERT INTO accounts (id, username, created_at, updated_at) VALUES \
         ($1, 'accept-recipient', now(), now()), \
         ($2, 'accept-author', now(), now())",
    )
    .bind(RECIPIENT)
    .bind(AUTHOR)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO conversations (id, created_at, updated_at) VALUES ($1, now(), now())")
        .bind(CONVERSATION)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO statuses \
         (id, account_id, conversation_id, text, visibility, created_at, updated_at) VALUES \
         ($1, $2, $3, 'direct', 3, now(), now()), \
         ($4, $2, NULL, 'public', 0, now(), now())",
    )
    .bind(DIRECT_STATUS)
    .bind(AUTHOR)
    .bind(CONVERSATION)
    .bind(PUBLIC_STATUS)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO mentions \
         (id, status_id, account_id, silent, created_at, updated_at) VALUES \
         ($1, $2, $3, FALSE, now(), now()), \
         ($4, $5, $3, FALSE, now(), now())",
    )
    .bind(DIRECT_MENTION)
    .bind(DIRECT_STATUS)
    .bind(RECIPIENT)
    .bind(PUBLIC_MENTION)
    .bind(PUBLIC_STATUS)
    .execute(&pool)
    .await
    .unwrap();
    for (mention_id, filtered) in [
        (DIRECT_MENTION, true),
        (PUBLIC_MENTION, true),
        (PUBLIC_MENTION, false),
    ] {
        sqlx::query(
            "INSERT INTO notifications \
             (account_id, activity_id, activity_type, type, filtered, from_account_id, created_at, updated_at) \
             VALUES ($1, $2, 'Mention', 'mention', $3, $4, now(), now())",
        )
        .bind(RECIPIENT)
        .bind(mention_id)
        .bind(filtered)
        .bind(AUTHOR)
        .execute(&pool)
        .await
        .unwrap();
    }

    let request = NotificationRequest::upsert(&pool, RECIPIENT, AUTHOR, PUBLIC_STATUS)
        .await
        .unwrap();
    let raw_before: Vec<String> = stream_job_payloads(&mut redis, "default").await;
    let before = raw_before
        .iter()
        .filter_map(|item| serde_json::from_str::<serde_json::Value>(item).ok())
        .filter(|item| item["class"] == "UnfilterNotificationsWorker")
        .count();

    let destroyed = accept_notification_request_service::call(&pool, &mut redis, &request)
        .await
        .unwrap();

    assert_eq!(destroyed, request);
    assert!(
        mastodon::models::notification_permission::NotificationPermission::exists(
            &pool, RECIPIENT, AUTHOR
        )
        .await
        .unwrap()
    );
    assert!(
        NotificationRequest::find_by_accounts(&pool, RECIPIENT, AUTHOR)
            .await
            .unwrap()
            .is_none()
    );
    let count: i64 = redis
        .get(format!("notification_unfilter_jobs:{RECIPIENT}"))
        .await
        .unwrap();
    assert_eq!(count, 1);
    let ttl: i64 = redis
        .ttl(format!("notification_unfilter_jobs:{RECIPIENT}"))
        .await
        .unwrap();
    assert!(ttl > 0 && ttl <= 30 * 60);
    let raw_after: Vec<String> = stream_job_payloads(&mut redis, "default").await;
    let jobs: Vec<serde_json::Value> = raw_after
        .iter()
        .filter_map(|item| serde_json::from_str::<serde_json::Value>(item).ok())
        .filter(|item| item["class"] == "UnfilterNotificationsWorker")
        .collect();
    assert_eq!(jobs.len(), before + 1);
    assert!(jobs
        .iter()
        .any(|item| item["args"] == serde_json::json!([RECIPIENT, AUTHOR])));

    let _: () = redis
        .set(
            format!("subscribed:timeline:{RECIPIENT}:notifications"),
            "1",
        )
        .await
        .unwrap();
    let channel = format!("timeline:{RECIPIENT}:notifications");
    let mut pubsub = client.get_async_pubsub().await.unwrap();
    pubsub.subscribe(&channel).await.unwrap();
    let mut messages = pubsub.on_message();

    unfilter_notifications_worker::perform(&pool, &mut redis, RECIPIENT, AUTHOR)
        .await
        .unwrap();

    let filtered: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM notifications \
         WHERE account_id = $1 AND from_account_id = $2 AND filtered = TRUE",
    )
    .bind(RECIPIENT)
    .bind(AUTHOR)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(filtered, 0);
    let conversation_statuses: Vec<i64> = sqlx::query_scalar(
        "SELECT unnest(status_ids) FROM account_conversations WHERE account_id = $1",
    )
    .bind(RECIPIENT)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(conversation_statuses, vec![DIRECT_STATUS]);
    let count: i64 = redis
        .get(format!("notification_unfilter_jobs:{RECIPIENT}"))
        .await
        .unwrap();
    assert_eq!(count, 0);
    let message = tokio::time::timeout(Duration::from_secs(2), messages.next())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(message.get_channel_name(), channel);
    assert_eq!(
        message.get_payload::<String>().unwrap(),
        r#"{"event":"notifications_merged","payload":"1"}"#
    );

    drop(messages);
    drop(pubsub);
    cleanup(&pool).await;
    let _: i64 = redis
        .del(&[
            format!("notification_unfilter_jobs:{RECIPIENT}"),
            format!("subscribed:timeline:{RECIPIENT}:notifications"),
        ])
        .await
        .unwrap();
}
