use crate::support::jobs::stream_job_payloads;
use mastodon::app::services::dismiss_notification_request_service;
use mastodon::app::workers::filtered_notification_cleanup_worker;
use mastodon::models::notification_request::NotificationRequest;
use sqlx::PgPool;

const RECIPIENT: i64 = 9_679_200_001;
const AUTHOR: i64 = 9_679_200_002;
const OTHER_AUTHOR: i64 = 9_679_200_003;
const STATUS: i64 = 9_679_200_004;

async fn connect() -> Option<(PgPool, redis::aio::ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379").await
}

async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM notification_requests WHERE account_id = $1")
        .bind(RECIPIENT)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM notifications WHERE account_id = $1")
        .bind(RECIPIENT)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM statuses WHERE id = $1")
        .bind(STATUS)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind([RECIPIENT, AUTHOR, OTHER_AUTHOR])
        .execute(pool)
        .await;
}

#[tokio::test]
async fn dismiss_enqueues_cleanup_destroys_request_and_worker_deletes_only_matching_filtered_rows()
{
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    cleanup(&pool).await;

    for (id, username) in [
        (RECIPIENT, "dismiss-recipient"),
        (AUTHOR, "dismiss-author"),
        (OTHER_AUTHOR, "dismiss-other-author"),
    ] {
        sqlx::query(
            "INSERT INTO accounts (id, username, created_at, updated_at) \
             VALUES ($1, $2, now(), now())",
        )
        .bind(id)
        .bind(username)
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO statuses (id, account_id, text, created_at, updated_at) \
         VALUES ($1, $2, '', now(), now())",
    )
    .bind(STATUS)
    .bind(AUTHOR)
    .execute(&pool)
    .await
    .unwrap();

    for (from_account_id, filtered) in [(AUTHOR, true), (AUTHOR, false), (OTHER_AUTHOR, true)] {
        sqlx::query(
            "INSERT INTO notifications \
             (account_id, activity_id, activity_type, type, filtered, from_account_id, created_at, updated_at) \
             VALUES ($1, $2, 'Mention', 'mention', $3, $4, now(), now())",
        )
        .bind(RECIPIENT)
        .bind(STATUS)
        .bind(filtered)
        .bind(from_account_id)
        .execute(&pool)
        .await
        .unwrap();
    }

    let request = NotificationRequest::upsert(&pool, RECIPIENT, AUTHOR, STATUS)
        .await
        .unwrap();
    let raw_before: Vec<String> = stream_job_payloads(&mut redis, "default").await;
    let before = raw_before
        .iter()
        .filter_map(|item| serde_json::from_str::<serde_json::Value>(item).ok())
        .filter(|item| item["class"] == "FilteredNotificationCleanupWorker")
        .count();

    dismiss_notification_request_service::call(&pool, &mut redis, &request)
        .await
        .unwrap();

    assert!(
        NotificationRequest::find_by_accounts(&pool, RECIPIENT, AUTHOR)
            .await
            .unwrap()
            .is_none()
    );
    let raw_after: Vec<String> = stream_job_payloads(&mut redis, "default").await;
    let jobs: Vec<serde_json::Value> = raw_after
        .iter()
        .filter_map(|item| serde_json::from_str::<serde_json::Value>(item).ok())
        .filter(|item| item["class"] == "FilteredNotificationCleanupWorker")
        .collect();
    assert_eq!(jobs.len(), before + 1);
    assert!(jobs
        .iter()
        .any(|item| { item["args"] == serde_json::json!([RECIPIENT, AUTHOR]) }));

    filtered_notification_cleanup_worker::perform(&pool, RECIPIENT, &[AUTHOR])
        .await
        .unwrap();
    let remaining: Vec<(i64, bool)> = sqlx::query_as(
        "SELECT from_account_id, filtered FROM notifications \
         WHERE account_id = $1 ORDER BY from_account_id, filtered",
    )
    .bind(RECIPIENT)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(remaining, vec![(AUTHOR, false), (OTHER_AUTHOR, true)]);

    cleanup(&pool).await;
}
