pub async fn stream_job_payloads(
    redis: &mut redis::aio::ConnectionManager,
    queue: &str,
) -> Vec<String> {
    mastodon::app::jobs::pending(redis, queue)
        .await
        .unwrap_or_default()
        .into_iter()
        .rev()
        .map(|(_, job)| {
            serde_json::json!({
                "class": job.kind,
                "args": job.payload,
                "queue": queue,
                "jid": job.id,
            })
            .to_string()
        })
        .collect()
}
