use std::future::Future;

tokio::task_local! {
    static CURRENT_BATCH_ID: String;
}

pub async fn scope<T>(id: String, future: impl Future<Output = T>) -> T {
    CURRENT_BATCH_ID.scope(id, future).await
}

pub async fn record(
    redis: &mut redis::aio::ConnectionManager,
    job_id: &str,
) -> Result<(), redis::RedisError> {
    record_all(redis, &[job_id.to_owned()]).await
}

pub async fn record_all(
    redis: &mut redis::aio::ConnectionManager,
    job_ids: &[String],
) -> Result<(), redis::RedisError> {
    let Ok(batch_id) = CURRENT_BATCH_ID.try_with(Clone::clone) else {
        return Ok(());
    };
    crate::models::worker_batch::WorkerBatch::new(Some(&batch_id))
        .add_jobs(redis, job_ids)
        .await
}
