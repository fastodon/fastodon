use std::time::Duration;

use mastodon::models::async_refresh::AsyncRefresh;
use mastodon::models::worker_batch::{WorkerBatch, TTL_SECONDS};
use redis::AsyncCommands;

#[tokio::test]
async fn worker_batch_redis_threshold_refresh_and_native_job_recording_are_wired() {
    let redis_url =
        std::env::var("TEST_REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379/5".to_owned());
    let Ok(client) = redis::Client::open(redis_url) else {
        return;
    };
    let Ok(mut redis) = tokio::time::timeout(
        Duration::from_secs(2),
        redis::aio::ConnectionManager::new(client),
    )
    .await
    else {
        return;
    };
    let Ok(ref mut redis) = redis else {
        return;
    };
    let batch = WorkerBatch::new(Some("persistence"));
    let refresh_key = "worker-batch-refresh";
    let _: i64 = redis::cmd("DEL")
        .arg("worker_batch:persistence")
        .arg("worker_batch:persistence:jobs")
        .arg(refresh_key)
        .query_async(redis)
        .await
        .unwrap();
    batch.add_jobs(redis, &[]).await.unwrap();
    assert!(batch.info(redis).await.unwrap().is_empty());
    AsyncRefresh::create(redis, refresh_key, true)
        .await
        .unwrap();
    batch.connect(redis, refresh_key, 0.5).await.unwrap();
    let info = batch.info(redis).await.unwrap();
    assert_eq!(
        info.get("async_refresh_key").map(String::as_str),
        Some(refresh_key)
    );
    assert_eq!(info.get("threshold").map(String::as_str), Some("0.5"));
    batch
        .within(|_| async {
            for job_id in ["foo", "bar", "baz"] {
                mastodon::support::mastodon::worker_batch_middleware::record(redis, job_id)
                    .await
                    .unwrap();
            }
        })
        .await;
    let mut jobs = batch.jobs(redis).await.unwrap();
    jobs.sort();
    assert_eq!(jobs, ["bar", "baz", "foo"]);
    assert_eq!(
        batch
            .info(redis)
            .await
            .unwrap()
            .get("pending")
            .map(String::as_str),
        Some("3")
    );
    let ttl: i64 = redis.ttl("worker_batch:persistence").await.unwrap();
    assert!(ttl > 0 && ttl <= TTL_SECONDS);
    batch.remove_job(redis, "foo", true).await.unwrap();
    let refresh = AsyncRefresh::new(redis, refresh_key).await.unwrap();
    assert_eq!(refresh.result_count(), Some(1));
    assert!(refresh.is_running());
    batch.remove_job(redis, "bar", false).await.unwrap();
    let refresh = AsyncRefresh::new(redis, refresh_key).await.unwrap();
    assert!(refresh.is_finished());
    assert!(batch.info(redis).await.unwrap().is_empty());
    assert!(batch.jobs(redis).await.unwrap().is_empty());
    assert_eq!(WorkerBatch::new(None).id().len(), 24);
    let _: i64 = redis.del(refresh_key).await.unwrap();
}
