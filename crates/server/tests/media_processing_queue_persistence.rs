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

/// The worker finds a queued upload's original where local storage keeps it, under an absolute
/// path, and converts it: a WebM becomes an H.264 MP4, as `VIDEO_CONVERTED_STYLES` make it.
#[tokio::test]
async fn the_processing_worker_converts_a_queued_webm_on_local_storage() {
    const WEBM: i64 = 9_612_004;
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    let ffmpeg = std::process::Command::new("ffmpeg")
        .arg("-version")
        .output();
    if !ffmpeg.is_ok_and(|output| output.status.success()) {
        eprintln!("skipping: no ffmpeg");
        return;
    }
    let _ = sqlx::query("DELETE FROM media_attachments WHERE id = $1")
        .bind(WEBM)
        .execute(&pool)
        .await;
    cleanup(&pool).await;
    sqlx::query(
        "INSERT INTO accounts (id, username, created_at, updated_at) \
         VALUES ($1, 'media-processing-queue', now(), now())",
    )
    .bind(ACCOUNT)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO media_attachments \
         (id, account_id, type, processing, file_content_type, file_file_name, created_at, updated_at) \
         VALUES ($1, $2, 2, 0, 'video/webm', 'clip.webm', now(), now())",
    )
    .bind(WEBM)
    .bind(ACCOUNT)
    .execute(&pool)
    .await
    .unwrap();

    let root = tempfile::tempdir().unwrap();
    let options = mastodon::config::paperclip::resolve(
        mastodon::config::env::process(),
        mastodon::config::env::RailsEnv::Test,
        root.path().to_str().unwrap(),
    );
    let store = mastodon::support::paperclip::storage::Backend::Filesystem;
    let row = MediaAttachmentRow::find_by_id(&pool, WEBM)
        .await
        .unwrap()
        .unwrap();
    let original = row
        .file_attachment()
        .path(&options, Some("original"))
        .unwrap()
        .unwrap();
    assert!(original.starts_with('/'), "{original}");
    std::fs::create_dir_all(std::path::Path::new(&original).parent().unwrap()).unwrap();
    let made = std::process::Command::new("ffmpeg")
        .args(["-loglevel", "error", "-y", "-f", "lavfi", "-i"])
        .arg("testsrc=duration=1:size=64x64:rate=10")
        .args(["-c:v", "libvpx-vp9", "-f", "webm"])
        .arg(&original)
        .status()
        .unwrap();
    assert!(made.success());

    mastodon::app::workers::post_process_media_worker::perform(
        &pool,
        &mastodon::models::concerns::attachmentable::Storage {
            options: &options,
            store: &store,
        },
        &store,
        WEBM,
        &mastodon::models::media_attachment::Binaries::resolve(mastodon::config::env::process()),
    )
    .await
    .unwrap();
    let after = MediaAttachmentRow::find_by_id(&pool, WEBM)
        .await
        .unwrap()
        .unwrap();
    let _ = sqlx::query("DELETE FROM media_attachments WHERE id = $1")
        .bind(WEBM)
        .execute(&pool)
        .await;
    cleanup(&pool).await;

    assert_eq!(after.file_content_type.as_deref(), Some("video/mp4"));
    assert!(
        after
            .file_file_name
            .as_deref()
            .is_some_and(|name| name.ends_with(".mp4")),
        "{:?}",
        after.file_file_name
    );
}
