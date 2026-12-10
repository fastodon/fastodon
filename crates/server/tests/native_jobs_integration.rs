use chrono::{Duration, TimeZone, Utc};
use mastodon::app::jobs;

async fn connect() -> Option<redis::aio::ConnectionManager> {
    crate::support::db::redis_from("TEST_NATIVE_JOBS_REDIS_URL", "redis://127.0.0.1:6379/14").await
}

#[tokio::test]
async fn native_jobs_schedule_retry_and_dead_letter() {
    let Some(mut redis) = connect().await else {
        return;
    };
    redis::cmd("FLUSHDB")
        .query_async::<()>(&mut redis)
        .await
        .unwrap();
    let now = Utc.with_ymd_and_hms(2026, 8, 2, 3, 4, 5).unwrap();
    let immediate = jobs::build("mail", serde_json::json!({"id": 1}), now, now);
    jobs::enqueue(&mut redis, "mailers", &immediate, now)
        .await
        .unwrap();
    let encoded: String = redis::cmd("LINDEX")
        .arg(jobs::queue_key("mailers"))
        .arg(-1)
        .query_async(&mut redis)
        .await
        .unwrap();
    let (queue, claimed) = jobs::claim_from(&mut redis, &[("mailers", "queue:mailers")], 1)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(queue, "mailers");
    assert_eq!(claimed.job, immediate);
    jobs::requeue(&mut redis, "mailers", &claimed)
        .await
        .unwrap();
    let restored: String = redis::cmd("LINDEX")
        .arg(jobs::queue_key("mailers"))
        .arg(-1)
        .query_async(&mut redis)
        .await
        .unwrap();
    assert_eq!(restored, encoded);
    let claimed = jobs::claim(&mut redis, "mailers", 1)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(claimed.job, immediate);

    let scheduled_at = now + Duration::minutes(2);
    let scheduled = jobs::build("mail", serde_json::json!({"id": 2}), scheduled_at, now);
    jobs::enqueue(&mut redis, "mailers", &scheduled, now)
        .await
        .unwrap();
    assert_eq!(
        jobs::promote_due(&mut redis, "mailers", now, 100)
            .await
            .unwrap(),
        0
    );
    assert_eq!(
        jobs::promote_due(&mut redis, "mailers", scheduled_at, 100)
            .await
            .unwrap(),
        1
    );
    let claimed = jobs::claim(&mut redis, "mailers", 1)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(claimed.job.id, scheduled.id);
    assert_eq!(claimed.job.kind, scheduled.kind);
    assert_eq!(claimed.job.payload, scheduled.payload);
    assert_eq!(claimed.job.enqueued_at, scheduled_at);
    assert_eq!(claimed.job.run_at, scheduled_at);

    let retry_at = scheduled_at + Duration::minutes(1);
    jobs::retry(
        &mut redis,
        "mailers",
        &claimed,
        "temporary failure",
        retry_at,
        scheduled_at,
    )
    .await
    .unwrap();
    jobs::promote_due(&mut redis, "mailers", retry_at, 100)
        .await
        .unwrap();
    let retried = jobs::claim(&mut redis, "mailers", 1)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(retried.job.attempts, 1);
    jobs::dead_letter(
        &mut redis,
        "mailers",
        &retried,
        "permanent failure",
        retry_at,
    )
    .await
    .unwrap();
    let dead: Vec<String> = redis::cmd("ZRANGE")
        .arg(jobs::DEAD_KEY)
        .arg(0)
        .arg(-1)
        .query_async(&mut redis)
        .await
        .unwrap();
    assert_eq!(dead.len(), 1);
    let dead: serde_json::Value = serde_json::from_str(&dead[0]).unwrap();
    assert_eq!(dead["retry_count"], 1);
    assert_eq!(dead["failed_at"], scheduled_at.timestamp_millis());
    assert_eq!(dead["error_message"], "permanent failure");

    let valid_after_malformed = jobs::build(
        "mail",
        serde_json::json!({"id": 3}),
        retry_at + Duration::minutes(1),
        retry_at,
    );
    jobs::enqueue(&mut redis, "mailers", &valid_after_malformed, retry_at)
        .await
        .unwrap();
    redis::cmd("ZADD")
        .arg(jobs::SCHEDULE_KEY)
        .arg(retry_at.timestamp())
        .arg("{")
        .query_async::<u64>(&mut redis)
        .await
        .unwrap();
    assert_eq!(
        jobs::promote_sidekiq_due(&mut redis, retry_at + Duration::minutes(1), 100)
            .await
            .unwrap(),
        1
    );
    let claimed = jobs::claim(&mut redis, "mailers", 1)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(claimed.job.id, valid_after_malformed.id);
    let dead: Vec<String> = redis::cmd("ZRANGE")
        .arg(jobs::DEAD_KEY)
        .arg(0)
        .arg(-1)
        .query_async(&mut redis)
        .await
        .unwrap();
    assert!(dead.iter().any(|entry| entry == "{"));

    let foreign = jobs::build(
        "mail",
        serde_json::json!({"id": 4}),
        retry_at + Duration::minutes(2),
        retry_at,
    );
    let targeted = jobs::build(
        "mail",
        serde_json::json!({"id": 5}),
        retry_at + Duration::minutes(2),
        retry_at,
    );
    let scheduled_score = (retry_at + Duration::minutes(2)).timestamp();
    for (jid, queue, payload) in [
        ("a", "other", foreign.payload.clone()),
        ("b", "mailers", targeted.payload.clone()),
    ] {
        redis::cmd("ZADD")
            .arg(jobs::SCHEDULE_KEY)
            .arg(scheduled_score)
            .arg(
                serde_json::json!({
                    "class": "mail",
                    "args": payload,
                    "jid": jid,
                    "queue": queue,
                    "created_at": retry_at.timestamp_millis(),
                })
                .to_string(),
            )
            .query_async::<u64>(&mut redis)
            .await
            .unwrap();
    }
    assert_eq!(
        jobs::promote_due(&mut redis, "mailers", retry_at + Duration::minutes(2), 1,)
            .await
            .unwrap(),
        1
    );
    let claimed = jobs::claim(&mut redis, "mailers", 1)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(claimed.job.id, "b");

    let unique = jobs::build(
        "AccountRefreshWorker",
        serde_json::json!([123, "x"]),
        retry_at,
        retry_at,
    );
    assert!(jobs::acquire_unique(&mut redis, "pull", &unique, 60)
        .await
        .unwrap());
    let digest = jobs::unique_key("pull", &unique.kind, &unique.payload);
    assert_eq!(
        digest,
        "uniquejobs:ff9e9d9426fb869d3cccf21fe10ee60272eb331f09414a2f9c1ccfcf8b1de837"
    );
    let owner: String = redis::cmd("GET")
        .arg(&digest)
        .query_async(&mut redis)
        .await
        .unwrap();
    assert_eq!(owner, unique.id);
    let locked_at: Option<f64> = redis::cmd("HGET")
        .arg(format!("{digest}:LOCKED"))
        .arg(&unique.id)
        .query_async(&mut redis)
        .await
        .unwrap();
    assert!(locked_at.is_some());
    let tracked: Option<f64> = redis::cmd("ZSCORE")
        .arg("uniquejobs:digests")
        .arg(&digest)
        .query_async(&mut redis)
        .await
        .unwrap();
    assert!(tracked.is_some());
    let original_digest = digest.clone();
    let cutover_value = serde_json::json!({
        "class": unique.kind,
        "args": unique.payload,
        "jid": unique.id,
        "queue": "retry",
        "lock_digest": original_digest,
    });
    redis::cmd("LPUSH")
        .arg(jobs::queue_key("retry"))
        .arg(cutover_value.to_string())
        .query_async::<u64>(&mut redis)
        .await
        .unwrap();
    let cutover = jobs::claim(&mut redis, "retry", 1).await.unwrap().unwrap();
    jobs::release_claimed_unique(&mut redis, "retry", &cutover)
        .await
        .unwrap();
    let exists: usize = redis::cmd("EXISTS")
        .arg(&original_digest)
        .arg(format!("{original_digest}:LOCKED"))
        .query_async(&mut redis)
        .await
        .unwrap();
    assert_eq!(exists, 0);

    assert!(jobs::acquire_unique(&mut redis, "pull", &unique, 60)
        .await
        .unwrap());
    let duplicate = jobs::build(
        "AccountRefreshWorker",
        serde_json::json!([123, "x"]),
        retry_at,
        retry_at,
    );
    assert!(!jobs::acquire_unique(&mut redis, "pull", &duplicate, 60)
        .await
        .unwrap());
    jobs::release_unique(&mut redis, "pull", &unique)
        .await
        .unwrap();
    let exists: usize = redis::cmd("EXISTS")
        .arg(&digest)
        .arg(format!("{digest}:LOCKED"))
        .query_async(&mut redis)
        .await
        .unwrap();
    assert_eq!(exists, 0);
    redis::cmd("FLUSHDB")
        .query_async::<()>(&mut redis)
        .await
        .unwrap();
}

/// The scheduled, retry and dead sets as the Sidekiq page manages them, in a database of
/// their own so `FLUSHDB` here does not race the test above.
#[tokio::test]
async fn job_sets_list_requeue_and_delete_like_sidekiq_web() {
    let Some(mut redis) =
        crate::support::db::redis_from("TEST_JOB_SETS_REDIS_URL", "redis://127.0.0.1:6379/13")
            .await
    else {
        return;
    };
    redis::cmd("FLUSHDB")
        .query_async::<()>(&mut redis)
        .await
        .unwrap();
    let now = Utc.with_ymd_and_hms(2026, 8, 2, 3, 4, 5).unwrap();

    // Three failures in the retry set, due a minute apart.
    for id in 1..=3 {
        let job = jobs::build("mail", serde_json::json!([id]), now, now);
        jobs::enqueue(&mut redis, "mailers", &job, now)
            .await
            .unwrap();
        let claimed = jobs::claim(&mut redis, "mailers", 1)
            .await
            .unwrap()
            .unwrap();
        let retry_at = now + Duration::minutes(id);
        jobs::retry(&mut redis, "mailers", &claimed, "boom", retry_at, now)
            .await
            .unwrap();
    }
    let page = jobs::sorted_page(&mut redis, jobs::RETRY_KEY, false, 0, 2)
        .await
        .unwrap();
    assert_eq!(page.len(), 2);
    assert_eq!(page[0].args, serde_json::json!([1]));
    assert_eq!(page[0].class, "mail");
    assert_eq!(page[0].queue, "mailers");
    assert_eq!(page[0].retry_count, Some(0));
    assert_eq!(page[0].error_message.as_deref(), Some("boom"));
    assert_eq!(page[0].at(), Some(now + Duration::minutes(1)));
    let newest = jobs::sorted_page(&mut redis, jobs::RETRY_KEY, true, 0, 1)
        .await
        .unwrap();
    assert_eq!(newest[0].args, serde_json::json!([3]));

    // "Retry now" queues the job at once, without counting the manual run.
    let later = now + Duration::seconds(30);
    let keys = vec![
        page[0].key(),
        "1.5-missing".to_owned(),
        "nonsense".to_owned(),
    ];
    assert_eq!(
        jobs::requeue_sorted(&mut redis, jobs::RETRY_KEY, &keys, later)
            .await
            .unwrap(),
        1
    );
    let queued: String = redis::cmd("LINDEX")
        .arg(jobs::queue_key("mailers"))
        .arg(0)
        .query_async(&mut redis)
        .await
        .unwrap();
    let queued: serde_json::Value = serde_json::from_str(&queued).unwrap();
    assert_eq!(queued["args"], serde_json::json!([1]));
    assert_eq!(queued["retry_count"], -1);
    assert_eq!(queued["enqueued_at"], later.timestamp_millis());
    assert!(queued.get("at").is_none());
    let claimed = jobs::claim(&mut redis, "mailers", 1)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(claimed.job.attempts, 0, "a manual retry is not an attempt");

    // "Delete" removes only the job it names.
    assert_eq!(
        jobs::delete_sorted(&mut redis, jobs::RETRY_KEY, &[page[1].key()])
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        jobs::sorted_size(&mut redis, jobs::RETRY_KEY)
            .await
            .unwrap(),
        1
    );

    // A scheduled job is added to its queue as it is, retry count and all.
    let scheduled = jobs::build(
        "mail",
        serde_json::json!([9]),
        now + Duration::hours(1),
        now,
    );
    jobs::enqueue(&mut redis, "mailers", &scheduled, now)
        .await
        .unwrap();
    let entry = jobs::sorted_page(&mut redis, jobs::SCHEDULE_KEY, false, 0, 1)
        .await
        .unwrap()
        .remove(0);
    assert_eq!(entry.jid, scheduled.id);
    assert_eq!(
        jobs::requeue_sorted(&mut redis, jobs::SCHEDULE_KEY, &[entry.key()], later)
            .await
            .unwrap(),
        1
    );
    let claimed = jobs::claim(&mut redis, "mailers", 1)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(claimed.job.id, scheduled.id);
    assert_eq!(claimed.job.attempts, 0);

    // "Retry all" on the dead set queues every job it can and leaves an unparseable one.
    for id in 10..=12 {
        let job = jobs::build("mail", serde_json::json!([id]), now, now);
        jobs::enqueue(&mut redis, "mailers", &job, now)
            .await
            .unwrap();
        let claimed = jobs::claim(&mut redis, "mailers", 1)
            .await
            .unwrap()
            .unwrap();
        jobs::dead_letter(&mut redis, "mailers", &claimed, "gone", now)
            .await
            .unwrap();
    }
    redis::cmd("ZADD")
        .arg(jobs::DEAD_KEY)
        .arg(now.timestamp())
        .arg("{")
        .query_async::<u64>(&mut redis)
        .await
        .unwrap();
    assert_eq!(
        jobs::requeue_all_sorted(&mut redis, jobs::DEAD_KEY, later)
            .await
            .unwrap(),
        3
    );
    // Ready to run; `queue_size` would also count the retry still waiting.
    assert_eq!(jobs::queue_backlog(&mut redis, "mailers").await.unwrap(), 3);
    assert_eq!(
        jobs::sorted_size(&mut redis, jobs::DEAD_KEY).await.unwrap(),
        1
    );

    // "Delete all" empties the set.
    assert_eq!(
        jobs::clear_sorted(&mut redis, jobs::DEAD_KEY)
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        jobs::sorted_size(&mut redis, jobs::DEAD_KEY).await.unwrap(),
        0
    );
    redis::cmd("FLUSHDB")
        .query_async::<()>(&mut redis)
        .await
        .unwrap();
}
