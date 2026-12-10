//! An upload sent to /api/v2/media in a larger format (video, audio, GIF) is stored queued and
//! must be handed to PostProcessMediaWorker, as Rails' `after_commit :enqueue_processing` does;
//! without the job it stays queued and can never be posted.
use mastodon::models::media_attachment::MediaAttachmentRow;
use sqlx::PgPool;

use crate::support::jobs::stream_job_payloads;

const ACCOUNT: i64 = 9_612_001;
const QUEUED: i64 = 9_612_002;
const DONE: i64 = 9_612_003;

async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM media_attachments WHERE id = ANY($1)")
        .bind(vec![QUEUED, DONE])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = $1")
        .bind(ACCOUNT)
        .execute(pool)
        .await;
}

#[tokio::test]
async fn a_queued_upload_is_handed_to_the_processing_worker_and_a_done_one_is_not() {
    let Some((pool, mut redis)) =
        crate::support::db::pg_and_redis("redis://127.0.0.1:6379/5").await
    else {
        return;
    };
    cleanup(&pool).await;
    sqlx::query(
        "INSERT INTO accounts (id, username, created_at, updated_at) \
         VALUES ($1, 'media-processing-queue', now(), now())",
    )
    .bind(ACCOUNT)
    .execute(&pool)
    .await
    .unwrap();
    for (id, processing) in [(QUEUED, 0), (DONE, 2)] {
        sqlx::query(
            "INSERT INTO media_attachments \
             (id, account_id, type, processing, file_content_type, file_file_name, created_at, updated_at) \
             VALUES ($1, $2, 2, $3, 'video/mp4', 'clip.mp4', now(), now())",
        )
        .bind(id)
        .bind(ACCOUNT)
        .bind(processing)
        .execute(&pool)
        .await
        .unwrap();
    }

    let queued = MediaAttachmentRow::find_by_id(&pool, QUEUED)
        .await
        .unwrap()
        .unwrap();
    let done = MediaAttachmentRow::find_by_id(&pool, DONE)
        .await
        .unwrap()
        .unwrap();
    assert!(queued
        .enqueue_processing(&mut redis)
        .await
        .unwrap()
        .is_some());
    assert!(done.enqueue_processing(&mut redis).await.unwrap().is_none());

    let jobs: Vec<serde_json::Value> = stream_job_payloads(&mut redis, "default")
        .await
        .iter()
        .filter_map(|raw| serde_json::from_str::<serde_json::Value>(raw).ok())
        .filter(|job| job["class"] == "PostProcessMediaWorker")
        .collect();
    cleanup(&pool).await;

    assert!(jobs
        .iter()
        .any(|job| job["args"] == serde_json::json!([QUEUED])));
    assert!(!jobs
        .iter()
        .any(|job| job["args"] == serde_json::json!([DONE])));
}
