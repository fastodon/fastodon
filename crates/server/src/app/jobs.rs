use chrono::{DateTime, Utc};
use redis::aio::ConnectionManager;
use redis::AsyncCommands;
use serde::ser::SerializeSeq;
use serde::{Serialize, Serializer};
use serde_json::Value;

static LOCK_UNIQUE: std::sync::LazyLock<redis::Script> = std::sync::LazyLock::new(|| {
    redis::Script::new("if redis.call('HLEN', KEYS[2]) > 0 then return 0 end redis.call('SET', KEYS[1], ARGV[1]) redis.call('ZADD', KEYS[4], ARGV[3], KEYS[1]) redis.call('HSET', KEYS[2], ARGV[1], ARGV[4]) if tonumber(ARGV[2]) > 0 then redis.call('PEXPIRE', KEYS[1], ARGV[2]) redis.call('PEXPIRE', KEYS[2], ARGV[2]) redis.call('PEXPIRE', KEYS[3], ARGV[2]) end return 1")
});
static UNLOCK_UNIQUE: std::sync::LazyLock<redis::Script> = std::sync::LazyLock::new(|| {
    redis::Script::new("if redis.call('HEXISTS', KEYS[2], ARGV[1]) == 0 then return 0 end redis.call('UNLINK', KEYS[1], KEYS[3], KEYS[2], KEYS[4]) redis.call('ZREM', KEYS[5], KEYS[1]) return 1")
});
static PROMOTE: std::sync::LazyLock<redis::Script> = std::sync::LazyLock::new(|| {
    redis::Script::new("if redis.call('ZREM', KEYS[1], ARGV[1]) == 0 then return 0 end redis.call('SADD', KEYS[2], ARGV[2]) redis.call('LPUSH', KEYS[3], ARGV[3]) return 1")
});
static MOVE_TO_DEAD: std::sync::LazyLock<redis::Script> = std::sync::LazyLock::new(|| {
    redis::Script::new("if redis.call('ZREM', KEYS[1], ARGV[1]) == 0 then return 0 end redis.call('ZADD', KEYS[2], ARGV[2], ARGV[1]) redis.call('ZREMRANGEBYSCORE', KEYS[2], '-inf', ARGV[3]) redis.call('ZREMRANGEBYRANK', KEYS[2], 0, ARGV[4]) return 1")
});

pub const DEAD_MAX_JOBS: i64 = 10_000;
pub const DEAD_TIMEOUT_SECONDS: i64 = 180 * 24 * 60 * 60;

#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub id: String,
    pub kind: String,
    pub payload: Value,
    pub attempts: u32,
    pub enqueued_at: DateTime<Utc>,
    pub run_at: DateTime<Utc>,
}

#[derive(Debug, PartialEq)]
pub struct ClaimedJob {
    pub job: Job,
    raw: String,
    lock_digest: Option<String>,
}

struct UniqueDigest<'a> {
    class: &'a str,
    lock_args: &'a Value,
    queue: &'a str,
}

impl Serialize for UniqueDigest<'_> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut values = serializer.serialize_seq(Some(3))?;
        values.serialize_element(&("class", self.class))?;
        values.serialize_element(&("lock_args", self.lock_args))?;
        values.serialize_element(&("queue", self.queue))?;
        values.end()
    }
}

impl ClaimedJob {
    pub fn work_payload(&self, queue: &str, now: DateTime<Utc>) -> String {
        serde_json::json!({
            "queue": queue,
            "payload": self.raw,
            "run_at": now.timestamp(),
        })
        .to_string()
    }
}

pub struct SidekiqStats {
    pub dead_size: u64,
    pub enqueued: u64,
    pub failed: u64,
    pub processed: u64,
    pub processes_size: u64,
    pub retry_size: u64,
    pub scheduled_size: u64,
    pub workers_size: u64,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Redis(#[from] redis::RedisError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error("Sidekiq job has no payload")]
    MissingPayload,
}

impl From<Error> for crate::error::AppError {
    fn from(error: Error) -> Self {
        match error {
            Error::Redis(error) => Self::Redis(error),
            Error::Json(error) => Self::Serialization(error),
            Error::MissingPayload => Self::Internal(error.to_string()),
        }
    }
}

pub fn build(kind: &str, payload: Value, run_at: DateTime<Utc>, now: DateTime<Utc>) -> Job {
    Job {
        id: crate::vendor::secure_random::hex(12),
        kind: kind.to_owned(),
        payload,
        attempts: 0,
        enqueued_at: now,
        run_at,
    }
}

pub fn unique_key(queue: &str, kind: &str, payload: &Value) -> String {
    format!(
        "uniquejobs:{}",
        unique_digest(queue, kind, &lock_args(kind, payload))
    )
}

/// `SidekiqUniqueJobs::LockArgs`: the job's arguments, or the leading ones its worker's
/// `lock_args_method` keeps.
pub fn lock_args(kind: &str, payload: &Value) -> Value {
    let kept = crate::app::workers::worker(kind).and_then(|worker| worker.lock_args_prefix());
    match (kept, payload) {
        (Some(kept), Value::Array(arguments)) => {
            Value::Array(arguments.iter().take(kept).cloned().collect())
        }
        _ => payload.clone(),
    }
}

fn unique_digest(queue: &str, kind: &str, payload: &Value) -> String {
    let digestable = UniqueDigest {
        class: kind,
        lock_args: payload,
        queue,
    };
    let bytes = serde_json::to_vec(&digestable).expect("unique job identity serializes");
    let digest = openssl::hash::hash(openssl::hash::MessageDigest::sha3_256(), &bytes)
        .expect("SHA3-256 is available");
    crate::vendor::hex::lower(&digest)
}

pub async fn acquire_unique(
    redis: &mut ConnectionManager,
    queue: &str,
    job: &Job,
    ttl_seconds: u64,
) -> Result<bool, redis::RedisError> {
    let digest = unique_key(queue, &job.kind, &job.payload);
    let locked = format!("{digest}:LOCKED");
    let info = format!("{digest}:INFO");
    let now = Utc::now();
    let acquired: i64 = LOCK_UNIQUE
        .key(&digest)
        .key(locked)
        .key(info)
        .key("uniquejobs:digests")
        .arg(&job.id)
        .arg(ttl_seconds.saturating_mul(1000))
        .arg(unique_score(job, now))
        .arg(timestamp_seconds(now))
        .invoke_async(redis)
        .await?;
    Ok(acquired == 1)
}

pub async fn release_unique(
    redis: &mut ConnectionManager,
    queue: &str,
    job: &Job,
) -> Result<(), redis::RedisError> {
    let digest = unique_key(queue, &job.kind, &job.payload);
    release_unique_digest(redis, &digest, &job.id).await
}

pub async fn release_claimed_unique(
    redis: &mut ConnectionManager,
    queue: &str,
    claimed: &ClaimedJob,
) -> Result<(), Error> {
    let digest = claimed
        .lock_digest
        .clone()
        .unwrap_or_else(|| unique_key(queue, &claimed.job.kind, &claimed.job.payload));
    release_unique_digest(redis, &digest, &claimed.job.id).await?;
    Ok(())
}

async fn release_unique_digest(
    redis: &mut ConnectionManager,
    digest: &str,
    job_id: &str,
) -> Result<(), redis::RedisError> {
    let _: i64 = UNLOCK_UNIQUE
        .key(digest)
        .key(format!("{digest}:LOCKED"))
        .key(format!("{digest}:INFO"))
        .key(format!("{digest}:PRIMED"))
        .key("uniquejobs:digests")
        .arg(job_id)
        .invoke_async(redis)
        .await?;
    Ok(())
}

pub async fn enqueue(
    redis: &mut ConnectionManager,
    queue: &str,
    job: &Job,
    now: DateTime<Utc>,
) -> Result<String, Error> {
    let encoded = sidekiq_encode(queue, job)?;
    if job.run_at <= now {
        let _: () = redis::pipe()
            .atomic()
            .cmd("SADD")
            .arg("queues")
            .arg(queue)
            .ignore()
            .cmd("LPUSH")
            .arg(queue_key(queue))
            .arg(encoded)
            .ignore()
            .query_async(redis)
            .await?;
        return Ok(job.id.clone());
    }
    let _: i64 = redis::cmd("ZADD")
        .arg(SCHEDULE_KEY)
        .arg(timestamp_seconds(job.run_at))
        .arg(encoded)
        .query_async(redis)
        .await?;
    Ok(job.id.clone())
}

pub async fn enqueue_bulk(
    redis: &mut ConnectionManager,
    queue: &str,
    jobs: &[Job],
) -> Result<(), Error> {
    if jobs.is_empty() {
        return Ok(());
    }
    let encoded = jobs
        .iter()
        .map(|job| sidekiq_encode(queue, job))
        .collect::<Result<Vec<_>, _>>()?;
    let _: () = redis::pipe()
        .atomic()
        .cmd("SADD")
        .arg("queues")
        .arg(queue)
        .ignore()
        .cmd("LPUSH")
        .arg(queue_key(queue))
        .arg(encoded)
        .ignore()
        .query_async(redis)
        .await?;
    Ok(())
}

pub async fn promote_due(
    redis: &mut ConnectionManager,
    queue: &str,
    now: DateTime<Utc>,
    limit: usize,
) -> Result<usize, Error> {
    promote_sidekiq_due_for(redis, now, limit, Some(queue)).await
}

pub async fn promote_sidekiq_due(
    redis: &mut ConnectionManager,
    now: DateTime<Utc>,
    limit: usize,
) -> Result<usize, Error> {
    promote_sidekiq_due_for(redis, now, limit, None).await
}

async fn promote_sidekiq_due_for(
    redis: &mut ConnectionManager,
    now: DateTime<Utc>,
    limit: usize,
    queue_filter: Option<&str>,
) -> Result<usize, Error> {
    if limit == 0 {
        return Ok(0);
    }
    let mut promoted = 0;
    for key in [SCHEDULE_KEY, RETRY_KEY] {
        let mut offset = 0;
        while promoted < limit {
            let entries: Vec<String> = redis::cmd("ZRANGEBYSCORE")
                .arg(key)
                .arg("-inf")
                .arg(timestamp_seconds(now))
                .arg("LIMIT")
                .arg(offset)
                .arg(1)
                .query_async(redis)
                .await?;
            let Some(encoded) = entries.into_iter().next() else {
                break;
            };
            let mut value: serde_json::Value = match serde_json::from_str(&encoded) {
                Ok(Value::Object(value)) => Value::Object(value),
                Ok(_) | Err(_) => {
                    quarantine_sorted_raw(redis, key, &encoded, now).await?;
                    continue;
                }
            };
            let queue = value
                .get("queue")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("default")
                .to_owned();
            if queue_filter.is_some_and(|filter| filter != queue) {
                offset += 1;
                continue;
            }
            let Some(object) = value.as_object_mut() else {
                continue;
            };
            object.remove("at");
            object.insert(
                "enqueued_at".to_owned(),
                Value::from(now.timestamp_millis()),
            );
            let promoted_entry = value.to_string();
            let removed: i64 = PROMOTE
                .key(key)
                .key("queues")
                .key(queue_key(&queue))
                .arg(&encoded)
                .arg(&queue)
                .arg(promoted_entry)
                .invoke_async(redis)
                .await?;
            if removed == 1 {
                promoted += 1;
            }
            offset = 0;
        }
        if promoted >= limit {
            break;
        }
    }
    Ok(promoted)
}

async fn quarantine_sorted_raw(
    redis: &mut ConnectionManager,
    source: &str,
    encoded: &str,
    now: DateTime<Utc>,
) -> Result<(), redis::RedisError> {
    let score = timestamp_seconds(now);
    let _: i64 = MOVE_TO_DEAD
        .key(source)
        .key(DEAD_KEY)
        .arg(encoded)
        .arg(score)
        .arg(score - DEAD_TIMEOUT_SECONDS as f64)
        .arg(-DEAD_MAX_JOBS)
        .invoke_async(redis)
        .await?;
    Ok(())
}

pub async fn remove_scheduled(
    redis: &mut ConnectionManager,
    queue: &str,
    kind: &str,
    matches: impl Fn(&Value) -> bool,
) -> Result<usize, Error> {
    let key = SCHEDULE_KEY;
    let members: Vec<String> = redis::cmd("ZRANGE")
        .arg(key)
        .arg(0)
        .arg(-1)
        .query_async(redis)
        .await?;
    let mut removed = 0;
    for member in members {
        let Ok(claimed) = parse_sidekiq_claim(&member) else {
            continue;
        };
        let value: Value = serde_json::from_str(&member)?;
        if value
            .get("queue")
            .and_then(Value::as_str)
            .unwrap_or("default")
            != queue
            || claimed.job.kind != kind
            || !matches(&claimed.job.payload)
        {
            continue;
        }
        let count: i64 = redis::cmd("ZREM")
            .arg(key)
            .arg(member)
            .query_async(redis)
            .await?;
        removed += count as usize;
    }
    Ok(removed)
}

pub async fn pending(
    redis: &mut ConnectionManager,
    queue: &str,
) -> Result<Vec<(String, Job)>, Error> {
    let entries: Vec<String> = redis::cmd("LRANGE")
        .arg(queue_key(queue))
        .arg(0)
        .arg(-1)
        .query_async(redis)
        .await?;
    let mut jobs = Vec::with_capacity(entries.len());
    for encoded in entries {
        let Ok(claimed) = parse_sidekiq_claim(&encoded) else {
            continue;
        };
        jobs.push((claimed.job.id.clone(), claimed.job));
    }
    Ok(jobs)
}

pub async fn discard(redis: &mut ConnectionManager, queue: &str, id: &str) -> Result<bool, Error> {
    let entries: Vec<String> = redis::cmd("LRANGE")
        .arg(queue_key(queue))
        .arg(0)
        .arg(-1)
        .query_async(redis)
        .await?;
    let Some((raw, claimed)) = entries.into_iter().find_map(|raw| {
        parse_sidekiq_claim(&raw)
            .ok()
            .filter(|claimed| claimed.job.id == id)
            .map(|claimed| (raw, claimed))
    }) else {
        return Ok(false);
    };
    let removed: i64 = redis::cmd("LREM")
        .arg(queue_key(queue))
        .arg(1)
        .arg(raw)
        .query_async(redis)
        .await?;
    // sidekiq-unique-jobs patches `Sidekiq::JobRecord#delete` to delete the job's lock with it;
    // otherwise a deleted job's lock would keep the same job from being queued again.
    if removed != 0 {
        release_claimed_unique(redis, queue, &claimed).await?;
    }
    Ok(removed != 0)
}

pub async fn claim(
    redis: &mut ConnectionManager,
    queue: &str,
    block_millis: usize,
) -> Result<Option<ClaimedJob>, Error> {
    let key = queue_key(queue);
    Ok(claim_from(redis, &[(queue, key.as_str())], block_millis)
        .await?
        .map(|(_, claimed)| claimed))
}

pub async fn claim_from(
    redis: &mut ConnectionManager,
    queues: &[(&str, &str)],
    block_millis: usize,
) -> Result<Option<(String, ClaimedJob)>, Error> {
    if queues.is_empty() {
        return Ok(None);
    }
    let mut command = redis::cmd("BRPOP");
    for (_, key) in queues {
        command.arg(*key);
    }
    let popped: Option<(String, String)> = command
        .arg((block_millis / 1000).max(1))
        .query_async(redis)
        .await?;
    if let Some((key, encoded)) = popped {
        let queue = queues
            .iter()
            .find_map(|(queue, redis_key)| (*redis_key == key).then_some(*queue))
            .unwrap_or_else(|| key.strip_prefix("queue:").unwrap_or(&key))
            .to_owned();
        return match parse_sidekiq_claim(&encoded) {
            Ok(claimed) => Ok(Some((queue, claimed))),
            Err(Error::Json(_) | Error::MissingPayload) => {
                dead_raw(redis, &encoded, Utc::now()).await?;
                Ok(None)
            }
            Err(error) => Err(error),
        };
    }
    Ok(None)
}

pub async fn requeue(
    redis: &mut ConnectionManager,
    queue: &str,
    claimed: &ClaimedJob,
) -> Result<(), Error> {
    let _: () = redis::pipe()
        .atomic()
        .cmd("SADD")
        .arg("queues")
        .arg(queue)
        .ignore()
        .cmd("RPUSH")
        .arg(queue_key(queue))
        .arg(&claimed.raw)
        .ignore()
        .query_async(redis)
        .await?;
    Ok(())
}

pub async fn retry(
    redis: &mut ConnectionManager,
    queue: &str,
    claimed: &ClaimedJob,
    error: &str,
    run_at: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Result<(), Error> {
    transition_sidekiq(redis, queue, claimed, error, run_at, now, false).await
}

pub async fn dead_letter(
    redis: &mut ConnectionManager,
    queue: &str,
    claimed: &ClaimedJob,
    error: &str,
    now: DateTime<Utc>,
) -> Result<(), Error> {
    transition_sidekiq(redis, queue, claimed, error, claimed.job.run_at, now, true).await
}

async fn transition_sidekiq(
    redis: &mut ConnectionManager,
    queue: &str,
    claimed: &ClaimedJob,
    error: &str,
    run_at: DateTime<Utc>,
    now: DateTime<Utc>,
    dead: bool,
) -> Result<(), Error> {
    let (encoded, queue) = sidekiq_failure_payload(claimed, queue, error, now)?;
    let key = if dead {
        DEAD_KEY.to_owned()
    } else if run_at > now {
        RETRY_KEY.to_owned()
    } else {
        queue_key(&queue)
    };
    if dead {
        dead_raw(redis, &encoded, now).await?;
    } else if run_at > now {
        let _: i64 = redis::cmd("ZADD")
            .arg(key)
            .arg(timestamp_seconds(run_at))
            .arg(encoded)
            .query_async(redis)
            .await?;
    } else {
        let _: () = redis::pipe()
            .atomic()
            .cmd("SADD")
            .arg("queues")
            .arg(&queue)
            .ignore()
            .cmd("LPUSH")
            .arg(key)
            .arg(encoded)
            .ignore()
            .query_async(redis)
            .await?;
    }
    Ok(())
}

fn sidekiq_failure_payload(
    claimed: &ClaimedJob,
    queue: &str,
    error: &str,
    now: DateTime<Utc>,
) -> Result<(String, String), Error> {
    let mut value: Value = serde_json::from_str(&claimed.raw)?;
    let object = value.as_object_mut().ok_or(Error::MissingPayload)?;
    let queue = object
        .get("retry_queue")
        .and_then(Value::as_str)
        .unwrap_or(queue)
        .to_owned();
    object.insert("queue".to_owned(), Value::String(queue.clone()));
    object.insert("error_message".to_owned(), Value::String(error.to_owned()));
    object.insert(
        "error_class".to_owned(),
        Value::String("RuntimeError".to_owned()),
    );
    if let Some(count) = object.get("retry_count").and_then(Value::as_u64) {
        object.insert("retried_at".to_owned(), Value::from(now.timestamp_millis()));
        object.insert(
            "retry_count".to_owned(),
            Value::from(count.saturating_add(1)),
        );
    } else {
        object.insert("failed_at".to_owned(), Value::from(now.timestamp_millis()));
        object.insert("retry_count".to_owned(), Value::from(0));
    }
    Ok((value.to_string(), queue))
}

async fn dead_raw(
    redis: &mut ConnectionManager,
    encoded: &str,
    now: DateTime<Utc>,
) -> Result<(), Error> {
    let score = timestamp_seconds(now);
    let _: () = redis::pipe()
        .atomic()
        .cmd("ZADD")
        .arg(DEAD_KEY)
        .arg(score)
        .arg(encoded)
        .ignore()
        .cmd("ZREMRANGEBYSCORE")
        .arg(DEAD_KEY)
        .arg("-inf")
        .arg(score - DEAD_TIMEOUT_SECONDS as f64)
        .ignore()
        .cmd("ZREMRANGEBYRANK")
        .arg(DEAD_KEY)
        .arg(0_i64)
        .arg(-DEAD_MAX_JOBS)
        .ignore()
        .query_async(redis)
        .await?;
    Ok(())
}

fn parse_sidekiq_claim(encoded: &str) -> Result<ClaimedJob, Error> {
    let value: serde_json::Value = serde_json::from_str(encoded)?;
    let kind = value
        .get("class")
        .and_then(serde_json::Value::as_str)
        .ok_or(Error::MissingPayload)?;
    let payload = value
        .get("args")
        .cloned()
        .unwrap_or_else(|| serde_json::json!([]));
    let id = value
        .get("jid")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let timestamp = |key| {
        value
            .get(key)
            .and_then(|value| parse_sidekiq_timestamp(key, value))
    };
    let enqueued_at = timestamp("enqueued_at")
        .or_else(|| timestamp("created_at"))
        .unwrap_or_else(Utc::now);
    let run_at = timestamp("at").unwrap_or(enqueued_at);
    Ok(ClaimedJob {
        job: Job {
            id,
            kind: kind.to_owned(),
            payload,
            attempts: value
                .get("retry_count")
                .and_then(serde_json::Value::as_u64)
                .map(|value| u32::try_from(value).unwrap_or(u32::MAX).saturating_add(1))
                .unwrap_or(0),
            enqueued_at,
            run_at,
        },
        raw: encoded.to_owned(),
        lock_digest: value
            .get("lock_digest")
            .or_else(|| value.get("unique_digest"))
            .and_then(Value::as_str)
            .map(str::to_owned),
    })
}

fn parse_sidekiq_timestamp(key: &str, value: &Value) -> Option<DateTime<Utc>> {
    if let Some(milliseconds) = value.as_i64() {
        return if key == "at" {
            DateTime::<Utc>::from_timestamp(milliseconds, 0)
        } else {
            DateTime::<Utc>::from_timestamp_millis(milliseconds)
        };
    }
    if let Some(milliseconds) = value.as_u64() {
        let value = i64::try_from(milliseconds).ok()?;
        return if key == "at" {
            DateTime::<Utc>::from_timestamp(value, 0)
        } else {
            DateTime::<Utc>::from_timestamp_millis(value)
        };
    }
    let seconds = value.as_f64()?;
    if !seconds.is_finite() {
        return None;
    }
    let milliseconds = seconds * 1000.0;
    if milliseconds < i64::MIN as f64 || milliseconds > i64::MAX as f64 {
        return None;
    }
    DateTime::<Utc>::from_timestamp_millis(milliseconds as i64)
}

fn sidekiq_encode(queue: &str, job: &Job) -> Result<String, Error> {
    let mut item = serde_json::json!({
        "class": job.kind,
        "args": job.payload,
        "jid": job.id,
        "queue": queue,
        "created_at": job.enqueued_at.timestamp_millis(),
    });
    if let Some(worker) = crate::app::workers::worker(&job.kind) {
        let object = item.as_object_mut().expect("Sidekiq job is an object");
        for (key, value) in worker.options {
            object.insert((*key).to_owned(), value.to_json());
        }
        if let Some(lock) = worker.lock() {
            object.insert("lock".to_owned(), Value::String(lock.to_owned()));
            object.insert("lock_args".to_owned(), lock_args(&job.kind, &job.payload));
            object.insert(
                "lock_prefix".to_owned(),
                Value::String("uniquejobs".to_owned()),
            );
            object.insert(
                "lock_digest".to_owned(),
                Value::String(unique_key(queue, &job.kind, &job.payload)),
            );
        }
    }
    let object = item.as_object_mut().expect("Sidekiq job is an object");
    let wrapped =
        crate::app::workers::mail_delivery_job::sidekiq_job_class(&job.kind, &job.payload);
    if wrapped != job.kind {
        // What `Sidekiq::Client` gives an ActiveJob: the default retry, and the job's name.
        object.insert("retry".to_owned(), Value::Bool(true));
        object.insert("wrapped".to_owned(), Value::String(wrapped.to_owned()));
    }
    if job.run_at <= job.enqueued_at {
        object.insert(
            "enqueued_at".to_owned(),
            Value::from(job.enqueued_at.timestamp_millis()),
        );
    }
    Ok(item.to_string())
}

fn timestamp_seconds(value: DateTime<Utc>) -> f64 {
    value.timestamp() as f64 + f64::from(value.timestamp_subsec_nanos()) / 1_000_000_000.0
}

fn unique_score(job: &Job, now: DateTime<Utc>) -> f64 {
    timestamp_seconds(if job.run_at > job.enqueued_at {
        job.run_at
    } else {
        now
    })
}

pub async fn queue_size(redis: &mut ConnectionManager, queue: &str) -> Result<usize, Error> {
    let pending: usize = redis.llen(queue_key(queue)).await?;
    let scheduled = sorted_queue_size(redis, SCHEDULE_KEY, queue).await?;
    let retry = sorted_queue_size(redis, RETRY_KEY, queue).await?;
    Ok(pending + scheduled + retry)
}

pub async fn queue_backlog(redis: &mut ConnectionManager, queue: &str) -> Result<u64, Error> {
    Ok(redis.llen(queue_key(queue)).await?)
}

pub async fn record_execution(
    redis: &mut ConnectionManager,
    failed: bool,
    now: DateTime<Utc>,
) -> Result<(), Error> {
    let date = now.format("%Y-%m-%d");
    let processed_daily = format!("stat:processed:{date}");
    let failed_daily = format!("stat:failed:{date}");
    let failed = u64::from(failed);
    let _: () = redis::pipe()
        .cmd("INCRBY")
        .arg("stat:processed")
        .arg(1_u64)
        .ignore()
        .cmd("INCRBY")
        .arg(&processed_daily)
        .arg(1_u64)
        .ignore()
        .cmd("EXPIRE")
        .arg(&processed_daily)
        .arg(157_680_000_u64)
        .ignore()
        .cmd("INCRBY")
        .arg("stat:failed")
        .arg(failed)
        .ignore()
        .cmd("INCRBY")
        .arg(&failed_daily)
        .arg(failed)
        .ignore()
        .cmd("EXPIRE")
        .arg(&failed_daily)
        .arg(157_680_000_u64)
        .ignore()
        .query_async(redis)
        .await?;
    Ok(())
}

pub async fn sidekiq_stats(redis: &mut ConnectionManager) -> Result<SidekiqStats, Error> {
    let (processed, failed, scheduled_size, retry_size, dead_size, processes_size): (
        Option<u64>,
        Option<u64>,
        u64,
        u64,
        u64,
        u64,
    ) = redis::pipe()
        .cmd("GET")
        .arg("stat:processed")
        .cmd("GET")
        .arg("stat:failed")
        .cmd("ZCARD")
        .arg(SCHEDULE_KEY)
        .cmd("ZCARD")
        .arg(RETRY_KEY)
        .cmd("ZCARD")
        .arg(DEAD_KEY)
        .cmd("SCARD")
        .arg("processes")
        .query_async(redis)
        .await?;
    let processes: Vec<String> = redis.smembers("processes").await?;
    let queues: Vec<String> = redis.smembers("queues").await?;
    let mut workers_size = 0_u64;
    for process in processes {
        workers_size = workers_size.saturating_add(
            redis
                .hget::<_, _, Option<u64>>(process, "busy")
                .await?
                .unwrap_or_default(),
        );
    }
    let mut enqueued = 0_u64;
    for queue in queues {
        enqueued = enqueued.saturating_add(queue_backlog(redis, &queue).await?);
    }
    Ok(SidekiqStats {
        dead_size,
        enqueued,
        failed: failed.unwrap_or_default(),
        processed: processed.unwrap_or_default(),
        processes_size,
        retry_size,
        scheduled_size,
        workers_size,
    })
}

async fn sorted_queue_size(
    redis: &mut ConnectionManager,
    key: &str,
    queue: &str,
) -> Result<usize, Error> {
    let entries: Vec<String> = redis::cmd("ZRANGE")
        .arg(key)
        .arg(0)
        .arg(-1)
        .query_async(redis)
        .await?;
    Ok(entries
        .iter()
        .filter_map(|entry| serde_json::from_str::<Value>(entry).ok())
        .filter(|entry| {
            entry
                .get("queue")
                .and_then(Value::as_str)
                .unwrap_or("default")
                == queue
        })
        .count())
}

pub async fn queue_latency_seconds(
    redis: &mut ConnectionManager,
    queue: &str,
    now: DateTime<Utc>,
) -> Result<f64, Error> {
    let Some(raw) = redis
        .lindex::<_, Option<String>>(queue_key(queue), -1)
        .await?
    else {
        return Ok(0.0);
    };
    let job = parse_sidekiq_claim(&raw)?.job;
    Ok(((now - job.enqueued_at).num_milliseconds() as f64 / 1000.0).max(0.0))
}

/// A job in the `schedule`, `retry` or `dead` set, as Sidekiq's web UI lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct SortedEntry {
    /// The member's score as Redis returns it: when the job runs, or when it died.
    pub score: String,
    pub jid: String,
    /// The job class, or the class an ActiveJob wrapper runs (Sidekiq's `display_class`).
    pub class: String,
    pub queue: String,
    pub args: Value,
    pub retry_count: Option<i64>,
    pub error_class: Option<String>,
    pub error_message: Option<String>,
    raw: String,
}

impl SortedEntry {
    fn parse(raw: String, score: String) -> Self {
        let value: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
        let text = |key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
        Self {
            jid: text("jid").unwrap_or_default(),
            class: text("wrapped")
                .or_else(|| text("class"))
                .unwrap_or_default(),
            queue: text("queue").unwrap_or_else(|| "default".to_owned()),
            args: value.get("args").cloned().unwrap_or(Value::Null),
            retry_count: value.get("retry_count").and_then(Value::as_i64),
            error_class: text("error_class"),
            error_message: text("error_message"),
            score,
            raw,
        }
    }

    /// The time the score stands for.
    pub fn at(&self) -> Option<DateTime<Utc>> {
        let seconds: f64 = self.score.parse().ok()?;
        seconds
            .is_finite()
            .then(|| DateTime::<Utc>::from_timestamp_millis((seconds * 1000.0) as i64))
            .flatten()
    }

    /// Sidekiq web's entry key, `"#{score}-#{jid}"`.
    pub fn key(&self) -> String {
        format!("{}-{}", self.score, self.jid)
    }
}

pub async fn sorted_size(redis: &mut ConnectionManager, set: &str) -> Result<u64, Error> {
    Ok(redis::cmd("ZCARD").arg(set).query_async(redis).await?)
}

/// One page of a sorted set: the soonest first, or with `newest_first` the latest first
/// (Sidekiq web lists dead jobs that way).
pub async fn sorted_page(
    redis: &mut ConnectionManager,
    set: &str,
    newest_first: bool,
    offset: usize,
    limit: usize,
) -> Result<Vec<SortedEntry>, Error> {
    if limit == 0 {
        return Ok(Vec::new());
    }
    let members: Vec<(String, String)> =
        redis::cmd(if newest_first { "ZREVRANGE" } else { "ZRANGE" })
            .arg(set)
            .arg(offset)
            .arg(offset + limit - 1)
            .arg("WITHSCORES")
            .query_async(redis)
            .await?;
    Ok(members
        .into_iter()
        .map(|(raw, score)| SortedEntry::parse(raw, score))
        .collect())
}

async fn find_sorted(
    redis: &mut ConnectionManager,
    set: &str,
    key: &str,
) -> Result<Option<SortedEntry>, Error> {
    let Some((score, jid)) = key.split_once('-') else {
        return Ok(None);
    };
    if !score.parse::<f64>().is_ok_and(f64::is_finite) {
        return Ok(None);
    }
    let members: Vec<(String, String)> = redis::cmd("ZRANGEBYSCORE")
        .arg(set)
        .arg(score)
        .arg(score)
        .arg("WITHSCORES")
        .query_async(redis)
        .await?;
    Ok(members
        .into_iter()
        .map(|(raw, score)| SortedEntry::parse(raw, score))
        .find(|entry| entry.jid == jid))
}

/// `SortedEntry#delete` for each of `keys` (Sidekiq web keys); returns how many were removed.
pub async fn delete_sorted(
    redis: &mut ConnectionManager,
    set: &str,
    keys: &[String],
) -> Result<usize, Error> {
    let mut removed = 0;
    for key in keys {
        if let Some(entry) = find_sorted(redis, set, key).await? {
            let count: i64 = redis::cmd("ZREM")
                .arg(set)
                .arg(&entry.raw)
                .query_async(redis)
                .await?;
            removed += count as usize;
        }
    }
    Ok(removed)
}

/// `SortedSet#clear`; returns how many jobs it held.
pub async fn clear_sorted(redis: &mut ConnectionManager, set: &str) -> Result<u64, Error> {
    let size = sorted_size(redis, set).await?;
    let _: i64 = redis::cmd("UNLINK").arg(set).query_async(redis).await?;
    Ok(size)
}

/// Pushes each of `keys` onto its queue now: `SortedEntry#retry` for the retry and dead sets,
/// which takes one off `retry_count` so the manual run is not counted, and `#add_to_queue`
/// for the schedule. Returns how many were queued.
///
/// Deviation: Sidekiq pushes through the unique-jobs middleware, which drops a dead job whose
/// lock another copy holds. The port takes the lock first and leaves such a job in the set.
pub async fn requeue_sorted(
    redis: &mut ConnectionManager,
    set: &str,
    keys: &[String],
    now: DateTime<Utc>,
) -> Result<usize, Error> {
    let mut queued = 0;
    for key in keys {
        if let Some(entry) = find_sorted(redis, set, key).await? {
            queued += usize::from(requeue_entry(redis, set, &entry, now).await?);
        }
    }
    Ok(queued)
}

/// `requeue_sorted` for every job in the set; returns how many were queued.
pub async fn requeue_all_sorted(
    redis: &mut ConnectionManager,
    set: &str,
    now: DateTime<Utc>,
) -> Result<usize, Error> {
    const BATCH: usize = 100;
    let mut queued = 0;
    // Jobs that stay behind (unparseable, or locked) are skipped past.
    let mut kept = 0;
    loop {
        let page = sorted_page(redis, set, false, kept, BATCH).await?;
        if page.is_empty() {
            return Ok(queued);
        }
        for entry in &page {
            if requeue_entry(redis, set, entry, now).await? {
                queued += 1;
            } else {
                kept += 1;
            }
        }
    }
}

async fn requeue_entry(
    redis: &mut ConnectionManager,
    set: &str,
    entry: &SortedEntry,
    now: DateTime<Utc>,
) -> Result<bool, Error> {
    let Ok(Value::Object(mut object)) = serde_json::from_str::<Value>(&entry.raw) else {
        return Ok(false);
    };
    if set != SCHEDULE_KEY {
        if let Some(count) = object.get("retry_count").and_then(Value::as_i64) {
            object.insert("retry_count".to_owned(), Value::from(count - 1));
        }
    }
    object.remove("at");
    object.insert(
        "enqueued_at".to_owned(),
        Value::from(now.timestamp_millis()),
    );
    let queue = entry.queue.clone();
    // A job's unique lock is released when it dies; retrying it takes the lock again.
    let relock = if set == DEAD_KEY && crate::app::workers::unique_jobs_enabled() {
        parse_sidekiq_claim(&entry.raw).ok().and_then(|claimed| {
            crate::app::workers::worker(&claimed.job.kind)
                .filter(|worker| worker.lock().is_some())
                .map(|worker| (worker, claimed.job))
        })
    } else {
        None
    };
    if let Some((worker, job)) = &relock {
        if !acquire_unique(redis, &queue, job, worker.lock_ttl()).await? {
            return Ok(false);
        }
    }
    let moved: i64 = PROMOTE
        .key(set)
        .key("queues")
        .key(queue_key(&queue))
        .arg(&entry.raw)
        .arg(&queue)
        .arg(Value::Object(object).to_string())
        .invoke_async(redis)
        .await?;
    if moved == 0 {
        if let Some((_, job)) = &relock {
            release_unique(redis, &queue, job).await?;
        }
    }
    Ok(moved == 1)
}

pub const SCHEDULE_KEY: &str = "schedule";
pub const RETRY_KEY: &str = "retry";
pub const DEAD_KEY: &str = "dead";

pub fn queue_key(queue: &str) -> String {
    format!("queue:{queue}")
}

pub async fn delete_all_unique_locks(redis: &mut ConnectionManager) -> Result<u64, Error> {
    let mut cursor = 0_u64;
    let mut deleted = 0_u64;
    loop {
        let (next, keys): (u64, Vec<String>) = redis::cmd("SCAN")
            .arg(cursor)
            .arg("MATCH")
            .arg("uniquejobs:*")
            .arg("COUNT")
            .arg(1000_u64)
            .query_async(redis)
            .await?;
        if !keys.is_empty() {
            deleted += redis::cmd("DEL")
                .arg(keys)
                .query_async::<u64>(redis)
                .await?;
        }
        cursor = next;
        if cursor == 0 {
            break;
        }
    }
    deleted += redis::cmd("DEL")
        .arg("uniquejobs:digests")
        .arg("uniquejobs:expiring_digests")
        .arg("uniquejobs:orphaned_digests")
        .arg("uniquejobs:changelog")
        .query_async::<u64>(redis)
        .await?;
    Ok(deleted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lock_args_method_keeps_only_the_leading_arguments() {
        let payload = serde_json::json!([42, true, false]);
        assert_eq!(
            lock_args("MultiMergeIntoOwnHomeWorker", &payload),
            serde_json::json!([42])
        );
        assert_eq!(
            unique_key("default", "MultiMergeIntoOwnHomeWorker", &payload),
            unique_key(
                "default",
                "MultiMergeIntoOwnHomeWorker",
                &serde_json::json!([42, false, true])
            )
        );
        assert_eq!(lock_args("AccountRefreshWorker", &payload), payload);
    }

    #[test]
    fn unique_digest_matches_sidekiq_unique_jobs_8_1() {
        assert_eq!(
            unique_digest(
                "pull",
                "AccountRefreshWorker",
                &serde_json::json!([123, "x"]),
            ),
            "ff9e9d9426fb869d3cccf21fe10ee60272eb331f09414a2f9c1ccfcf8b1de837"
        );
    }

    #[test]
    fn sidekiq_compatibility_uses_sidekiq_timestamp_and_jid_formats() {
        let milliseconds = 1_725_000_000_123_i64;
        let raw = serde_json::json!({
            "class": "ExampleWorker",
            "args": [],
            "jid": "existing",
            "created_at": milliseconds - 100,
            "enqueued_at": milliseconds,
            "at": 1_725_000_001,
        })
        .to_string();
        let claimed = parse_sidekiq_claim(&raw).unwrap();
        assert_eq!(claimed.job.enqueued_at.timestamp_millis(), milliseconds);
        assert_eq!(claimed.job.run_at.timestamp_millis(), 1_725_000_001_000);

        let raw = serde_json::json!({
            "class": "ExampleWorker",
            "args": [],
            "jid": "legacy",
            "created_at": 1_725_000_000.5,
        })
        .to_string();
        let claimed = parse_sidekiq_claim(&raw).unwrap();
        assert_eq!(
            claimed.job.enqueued_at.timestamp_millis(),
            1_725_000_000_500
        );

        let now = DateTime::<Utc>::from_timestamp_millis(milliseconds).unwrap();
        let job = build("mail", serde_json::json!({}), now, now);
        assert_eq!(job.id.len(), 24);
        assert!(job
            .id
            .chars()
            .all(|value| value.is_ascii_hexdigit() && !value.is_ascii_uppercase()));
        let encoded: Value =
            serde_json::from_str(&sidekiq_encode("mailers", &job).unwrap()).unwrap();
        assert_eq!(encoded["created_at"], milliseconds);
        assert_eq!(encoded["enqueued_at"], milliseconds);
        assert_eq!(unique_score(&job, now), timestamp_seconds(now));

        let scheduled = build(
            "mail",
            serde_json::json!({}),
            now + chrono::Duration::seconds(60),
            now,
        );
        let encoded: Value =
            serde_json::from_str(&sidekiq_encode("mailers", &scheduled).unwrap()).unwrap();
        assert!(encoded.get("at").is_none());
        assert!(encoded.get("enqueued_at").is_none());
        assert_eq!(
            unique_score(&scheduled, now),
            timestamp_seconds(scheduled.run_at)
        );
    }

    #[test]
    fn sidekiq_compatibility_preserves_payload_fields_and_first_failure_time() {
        let validation_if_any = 1_724_000_000_000_i64;
        let now = DateTime::<Utc>::from_timestamp_millis(1_725_000_000_123).unwrap();
        let raw = serde_json::json!({
            "class": "Sidekiq::ActiveJob::Wrapper",
            "wrapped": "ActionMailer::MailDeliveryJob",
            "args": [{"job_class": "ActionMailer::MailDeliveryJob"}],
            "jid": "existing",
            "queue": "mailers",
            "lock_digest": "uniquejobs:existing",
            "retry_queue": "critical",
            "retry_count": 3,
            "failed_at": validation_if_any,
            "error_backtrace": "compressed",
            "custom": {"retained": true},
        })
        .to_string();
        let claimed = parse_sidekiq_claim(&raw).unwrap();
        assert_eq!(claimed.lock_digest.as_deref(), Some("uniquejobs:existing"));
        let (encoded, queue) =
            sidekiq_failure_payload(&claimed, "mailers", "failure", now).unwrap();
        let value: Value = serde_json::from_str(&encoded).unwrap();
        assert_eq!(queue, "critical");
        assert_eq!(value["queue"], "critical");
        assert_eq!(value["retry_count"], 4);
        assert_eq!(value["failed_at"], validation_if_any);
        assert_eq!(value["retried_at"], now.timestamp_millis());
        assert_eq!(value["error_message"], "failure");
        assert_eq!(value["error_class"], "RuntimeError");
        assert_eq!(value["error_backtrace"], "compressed");
        assert_eq!(value["custom"], serde_json::json!({"retained": true}));
        assert_eq!(value["wrapped"], "ActionMailer::MailDeliveryJob");

        let raw = serde_json::json!({
            "class": "ExampleWorker",
            "args": [],
            "jid": "first",
            "queue": "default",
        })
        .to_string();
        let claimed = parse_sidekiq_claim(&raw).unwrap();
        let (encoded, _) =
            sidekiq_failure_payload(&claimed, "default", "first failure", now).unwrap();
        let value: Value = serde_json::from_str(&encoded).unwrap();
        assert_eq!(value["retry_count"], 0);
        assert_eq!(value["failed_at"], now.timestamp_millis());
        assert!(value.get("retried_at").is_none());
    }
}
