use crate::vendor::ruby_string::is_blank;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration as StdDuration, SystemTime};

use chrono::{DateTime, Duration, Utc};
use futures_util::future::LocalBoxFuture;
use futures_util::stream::{FuturesUnordered, StreamExt};
use futures_util::FutureExt;
use redis::aio::ConnectionManager;
use serde::Deserialize;
use serde_json::Value;
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;
use tracing::Instrument;

use crate::app::helpers::database_helper::Database;
use crate::app::jobs;
use crate::app::mailers::delivery::DeliveryConfig;
use crate::app::services::activitypub_context::Runtime as ActivityPubRuntime;
use crate::config::{Env, Hosts, RailsEnv};
use crate::error::{AppError, AppResult};
use crate::models::concerns::attachmentable::Storage;
use crate::support::mastodon::prometheus_exporter::local_server::Runtime as PrometheusRuntime;

pub const BLOCK_MILLIS: usize = 2_000;
pub const PROMOTE_LIMIT: usize = 100;
pub const SCHEDULER_POLL_SECONDS: u64 = 1;
pub const HEARTBEAT_KEY: &str = "mastodon-rs:worker:heartbeat";
pub const HEARTBEAT_TTL_SECONDS: usize = 30;
pub const JOB_DRAIN_SECONDS: u64 = 10;
pub const PROCESS_EXIT_SECONDS: u64 = 14;

const QUEUES: [QueueDescriptor; 7] = [
    QueueDescriptor::new("default", "queue:default", 8),
    QueueDescriptor::new("push", "queue:push", 6),
    QueueDescriptor::new("ingress", "queue:ingress", 4),
    QueueDescriptor::new("mailers", "queue:mailers", 2),
    QueueDescriptor::new("pull", "queue:pull", 1),
    QueueDescriptor::new("scheduler", "queue:scheduler", 1),
    QueueDescriptor::new("fasp", "queue:fasp", 1),
];

struct WorkerRuntime {
    env: Env,
    database: Database,
    application_redis: ConnectionManager,
    activitypub: Arc<ActivityPubRuntime>,
    prometheus: PrometheusRuntime,
    process: Arc<WorkerProcess>,
    paperclip: crate::support::paperclip::attachment::Options,
    elasticsearch: crate::config::chewy::Elasticsearch,
    delivery: DeliveryConfig,
    secret_key_base: String,
    rails_root: PathBuf,
    logo_url: String,
    vite: crate::ViteRuntime,
    local_domain: String,
    email_subscriptions_configured: bool,
    omniauth_only: bool,
    sso_account_sign_up: Option<String>,
    self_destruct: bool,
}

impl WorkerRuntime {
    fn storage<'a>(
        &'a self,
        store: &'a crate::support::paperclip::storage::Backend,
    ) -> Storage<'a> {
        Storage {
            options: &self.paperclip,
            store,
        }
    }
}

struct JobClock {
    now: DateTime<Utc>,
    date: String,
    created: String,
}

impl JobClock {
    fn now() -> Self {
        let now = Utc::now();
        Self {
            now,
            date: crate::app::services::activitypub_context::http_date(now),
            created: crate::app::services::activitypub_context::signature_created(now),
        }
    }
}

#[derive(Clone, Copy)]
struct Schedule {
    kind: &'static str,
    interval_seconds: i64,
    offset_seconds: i64,
}

#[derive(Clone, Copy)]
struct ShutdownDeadlines {
    drain: Instant,
    exit: Instant,
}

struct ProcessedJob {
    success: bool,
    dead: bool,
    duration: StdDuration,
}

struct ActiveJob {
    queue: String,
    kind: String,
    id: String,
}

enum WorkerSignal {
    Quiet,
    Terminate,
}

struct WorkerProcess {
    identity: String,
    tag: String,
    info: String,
    concurrency: usize,
    queues: [&'static str; QUEUES.len()],
    queue_label: String,
    busy: AtomicUsize,
    active: Mutex<Vec<Option<ActiveJob>>>,
}

struct BusyGuard {
    process: Arc<WorkerProcess>,
    index: usize,
}

struct QueueRng(u64);

#[derive(Clone, Copy)]
struct QueueDescriptor {
    name: &'static str,
    redis_key: &'static str,
    weight: usize,
}

struct ReadyFile(Option<PathBuf>);

impl QueueDescriptor {
    const fn new(name: &'static str, redis_key: &'static str, weight: usize) -> Self {
        Self {
            name,
            redis_key,
            weight,
        }
    }
}

impl WorkerProcess {
    fn new(concurrency: usize, rails_root: &Path) -> Self {
        let hostname = crate::support::mastodon::prometheus_exporter::local_server::hostname();
        let identity = format!(
            "{hostname}:{}:{}",
            std::process::id(),
            crate::vendor::secure_random::hex(6)
        );
        let queues = QUEUES.map(|queue| queue.name);
        let mut sorted_queues = queues;
        sorted_queues.sort_unstable();
        let queue_label = sorted_queues.join(",");
        let tag = rails_root
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or_default()
            .to_owned();
        let weights = QUEUES
            .iter()
            .map(|queue| (queue.name.to_owned(), Value::from(queue.weight)))
            .collect::<serde_json::Map<_, _>>();
        let info = serde_json::json!({
            "hostname": hostname,
            "started_at": Utc::now().timestamp_millis() as f64 / 1000.0,
            "pid": std::process::id(),
            "tag": tag,
            "capsules": {
                "default": {
                    "concurrency": concurrency,
                    "mode": "weighted",
                    "weights": weights,
                },
            },
            "queues": queues,
            "weights": [weights],
            "labels": [],
            "identity": identity,
            "version": "8.1.6",
            "embedded": false,
        })
        .to_string();
        Self {
            identity,
            tag,
            info,
            concurrency,
            queues,
            queue_label,
            busy: AtomicUsize::new(0),
            active: Mutex::new((0..concurrency).map(|_| None).collect()),
        }
    }

    fn begin(self: &Arc<Self>, index: usize, queue: &str, claimed: &jobs::ClaimedJob) -> BusyGuard {
        let job_class =
            super::mail_delivery_job::sidekiq_job_class(&claimed.job.kind, &claimed.job.payload);
        self.busy.fetch_add(1, Ordering::Relaxed);
        let mut active = self
            .active
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        active[index] = Some(ActiveJob {
            queue: queue.to_owned(),
            kind: job_class.to_owned(),
            id: claimed.job.id.clone(),
        });
        BusyGuard {
            process: self.clone(),
            index,
        }
    }

    fn busy(&self) -> usize {
        self.busy.load(Ordering::Relaxed)
    }
}

impl Drop for BusyGuard {
    fn drop(&mut self) {
        let mut active = self
            .process
            .active
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        active[self.index].take();
        self.process.busy.fetch_sub(1, Ordering::Relaxed);
    }
}

impl QueueRng {
    fn new() -> Self {
        let mut bytes = [0_u8; 8];
        openssl::rand::rand_bytes(&mut bytes).expect("CSPRNG failure");
        Self(u64::from_ne_bytes(bytes).max(1))
    }

    fn next(&mut self) -> u64 {
        let mut value = self.0;
        value ^= value >> 12;
        value ^= value << 25;
        value ^= value >> 27;
        self.0 = value;
        value.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn index(&mut self, upper: usize) -> usize {
        let upper = upper as u64;
        let threshold = upper.wrapping_neg() % upper;
        loop {
            let value = self.next();
            if value >= threshold {
                return (value % upper) as usize;
            }
        }
    }
}

impl ReadyFile {
    fn resolve(env: &Env, rails_root: &Path) -> std::io::Result<Self> {
        let Some(filename) = crate::config::env::get(env, "MASTODON_SIDEKIQ_READY_FILENAME") else {
            return Ok(Self(None));
        };
        if Path::new(filename).file_name() != Some(std::ffi::OsStr::new(filename)) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "MASTODON_SIDEKIQ_READY_FILENAME is not a valid filename",
            ));
        }
        Ok(Self(Some(rails_root.join("tmp").join(filename))))
    }

    fn touch(&self) -> std::io::Result<()> {
        let Some(path) = &self.0 else {
            return Ok(());
        };
        let file = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .open(path)?;
        file.set_modified(SystemTime::now())
    }

    fn remove(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

impl Drop for ReadyFile {
    fn drop(&mut self) {
        if let Some(path) = &self.0 {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn shutdown_deadlines(now: Instant) -> ShutdownDeadlines {
    ShutdownDeadlines {
        drain: now + StdDuration::from_secs(JOB_DRAIN_SECONDS),
        exit: now + StdDuration::from_secs(PROCESS_EXIT_SECONDS),
    }
}

/// Runs jobs until `stop` resolves, then drains them.
pub async fn run(
    env: &Env,
    stop: impl std::future::Future<Output = ()>,
) -> Result<(), Box<dyn std::error::Error>> {
    let concurrency = crate::config::database::sidekiq_concurrency(env);
    if concurrency == 0 {
        return Err("SIDEKIQ_CONCURRENCY must be greater than zero".into());
    }
    let rails_env = RailsEnv::from_env(env);
    let database = Database::connect(env, rails_env, true).await?;
    let environment = crate::app::lib::request::Environment::resolve(env, rails_env)?;
    let rails_root = crate::config::paths::rails_root(env);
    let mut ready_file = ReadyFile::resolve(env, &rails_root)?;
    let hosts = Hosts::resolve(env, rails_env);
    let renderer = crate::app::lib::inline_renderer::Renderer::resolve(env, rails_env);
    let vite_config =
        crate::vendor::vite_ruby::Config::resolve(env, rails_env, &rails_root.to_string_lossy());
    // As the web server does: at boot, building in the test environment when it's missing.
    let vite = crate::ViteRuntime {
        manifest: vite_config.load_manifest_or_build().await,
        config: vite_config,
    };
    let logo_url = super::mail_delivery_job::frontend_asset_url(
        &vite,
        &renderer,
        "images/mailer-new/common/logo-header.png",
    )
    .map_err(|error| format!("mailer logo URL failed: {error:?}"))?;
    let secret_key_base = crate::config::env::get(env, "SECRET_KEY_BASE")
        .filter(|value| !value.is_empty())
        .ok_or("SECRET_KEY_BASE is required")?
        .to_owned();
    let activitypub = Arc::new(ActivityPubRuntime::resolve(env, rails_env, environment));
    let application_redis = crate::config::redis::connect().await?;
    let prometheus =
        PrometheusRuntime::resolve(crate::config::prometheus_exporter::Config::resolve(env));
    let process = Arc::new(WorkerProcess::new(concurrency as usize, &rails_root));
    let self_destruct = activitypub.self_destruct;
    let runtime = Arc::new(WorkerRuntime {
        env: env.clone(),
        database,
        application_redis,
        activitypub,
        prometheus,
        process,
        paperclip: crate::config::paperclip::resolve(env, rails_env, &rails_root.to_string_lossy()),
        elasticsearch: crate::config::chewy::Elasticsearch::resolve(env, rails_env),
        delivery: DeliveryConfig::from_env(env, &hosts.local_domain),
        secret_key_base,
        rails_root,
        logo_url,
        vite,
        local_domain: hosts.local_domain,
        email_subscriptions_configured: crate::config::email_subscriptions::enabled(env),
        omniauth_only: crate::config::env::is_true(env, "OMNIAUTH_ONLY"),
        sso_account_sign_up: crate::config::env::get(env, "SSO_ACCOUNT_SIGN_UP")
            .filter(|value| !value.is_empty())
            .map(str::to_owned),
        self_destruct,
    });
    ready_file.touch()?;
    let mut tasks: FuturesUnordered<
        LocalBoxFuture<'_, Result<(), Box<dyn std::error::Error + Send + Sync>>>,
    > = FuturesUnordered::new();
    let (quiet_sender, quiet) = watch::channel(false);
    let (shutdown_sender, shutdown) = watch::channel(None);
    let (control_sender, mut controls) = mpsc::unbounded_channel();
    for index in 0..concurrency as usize {
        tasks.push(consume(runtime.clone(), index, quiet.clone(), shutdown.clone()).boxed_local());
    }
    tasks.push(stop_on_quiet(schedule(runtime.clone()), quiet.clone()).boxed_local());
    tasks.push(
        stop_on_shutdown(
            heartbeat(runtime.process.clone(), quiet.clone(), control_sender),
            shutdown.clone(),
        )
        .boxed_local(),
    );
    if runtime.prometheus.enabled() {
        tasks.push(
            stop_on_shutdown(
                prometheus_metrics(
                    runtime.prometheus.clone(),
                    runtime.database.pools(),
                    runtime.process.clone(),
                    quiet,
                ),
                shutdown,
            )
            .boxed_local(),
        );
    }

    let mut signal = std::pin::pin!(stop);
    let task_error = loop {
        tokio::select! {
            biased;
            _ = &mut signal => break None,
            Some(control) = controls.recv() => match control {
                WorkerSignal::Quiet => {
                    quiet_sender.send_replace(true);
                    tracing::info!("native worker no longer accepting new work");
                }
                WorkerSignal::Terminate => break None,
            },
            result = tasks.next() => match result {
                Some(Ok(())) => {}
                Some(Err(error)) => {
                    tracing::error!(%error, "native worker task failed");
                    break Some(std::io::Error::other(error.to_string()));
                }
                None => break Some(std::io::Error::other("all native worker tasks stopped")),
            }
        }
    };

    let deadlines = shutdown_deadlines(Instant::now());
    ready_file.remove();
    quiet_sender.send_replace(true);
    shutdown_sender.send_replace(Some(deadlines));
    tracing::info!("native worker no longer accepting new work");
    let drain = async {
        while let Some(result) = tasks.next().await {
            if let Err(error) = result {
                tracing::error!(%error, "native worker task failed during shutdown");
            }
        }
    };
    if tokio::time::timeout_at(deadlines.exit, drain)
        .await
        .is_err()
    {
        tracing::warn!("native worker shutdown deadline reached");
    }
    let cleanup = async {
        let (_, heartbeat) = tokio::join!(
            runtime.prometheus.flush(StdDuration::from_secs(10)),
            clear_heartbeat(&runtime.process)
        );
        if let Err(error) = heartbeat {
            tracing::warn!(%error, "native worker heartbeat cleanup failed");
        }
    };
    let _ = finish_before(deadlines.exit, cleanup).await;
    if let Some(error) = task_error {
        return Err(Box::new(error));
    }
    Ok(())
}

async fn stop_on_shutdown<F>(
    future: F,
    mut shutdown: watch::Receiver<Option<ShutdownDeadlines>>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>>
where
    F: Future<Output = Result<(), Box<dyn std::error::Error + Send + Sync>>>,
{
    tokio::select! {
        biased;
        _ = wait_for_shutdown(&mut shutdown) => Ok(()),
        result = future => result,
    }
}

async fn stop_on_quiet<F>(
    future: F,
    mut quiet: watch::Receiver<bool>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>>
where
    F: Future<Output = Result<(), Box<dyn std::error::Error + Send + Sync>>>,
{
    tokio::select! {
        biased;
        _ = wait_for_quiet(&mut quiet) => Ok(()),
        result = future => result,
    }
}

async fn wait_for_quiet(quiet: &mut watch::Receiver<bool>) {
    loop {
        if *quiet.borrow_and_update() {
            return;
        }
        if quiet.changed().await.is_err() {
            return;
        }
    }
}

async fn wait_for_shutdown(
    shutdown: &mut watch::Receiver<Option<ShutdownDeadlines>>,
) -> ShutdownDeadlines {
    loop {
        if let Some(deadlines) = *shutdown.borrow_and_update() {
            return deadlines;
        }
        if shutdown.changed().await.is_err() {
            return shutdown_deadlines(Instant::now());
        }
    }
}

async fn finish_before<F>(deadline: Instant, future: F) -> Option<F::Output>
where
    F: Future,
{
    tokio::time::timeout_at(deadline, future).await.ok()
}

async fn heartbeat(
    process: Arc<WorkerProcess>,
    quiet: watch::Receiver<bool>,
    controls: mpsc::UnboundedSender<WorkerSignal>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let mut redis = connect_sidekiq_with_retry("heartbeat").await;
    let mut interval = tokio::time::interval(std::time::Duration::from_secs(10));
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        interval.tick().await;
        let result: redis::RedisResult<()> = async {
            write_heartbeat(&mut redis, &process, *quiet.borrow()).await?;
            handle_remote_signal(&mut redis, &process, &controls).await?;
            cleanup_stale_processes(&mut redis).await
        }
        .await;
        if let Err(error) = result {
            tracing::warn!(%error, "native worker heartbeat failed");
            redis = connect_sidekiq_with_retry("heartbeat").await;
        }
    }
}

async fn connect_sidekiq_with_retry(component: &str) -> ConnectionManager {
    loop {
        match crate::config::redis::connect_sidekiq().await {
            Ok(redis) => return redis,
            Err(error) => {
                tracing::warn!(%error, component, "native worker Redis connection failed")
            }
        }
        tokio::time::sleep(StdDuration::from_secs(1)).await;
    }
}

async fn handle_remote_signal(
    redis: &mut ConnectionManager,
    process: &WorkerProcess,
    controls: &mpsc::UnboundedSender<WorkerSignal>,
) -> redis::RedisResult<()> {
    let signal: Option<String> = redis::cmd("RPOP")
        .arg(format!("{}-signals", process.identity))
        .query_async(redis)
        .await?;
    match signal.as_deref() {
        Some("TERM") => {
            let _ = controls.send(WorkerSignal::Terminate);
        }
        Some("TSTP") => {
            let _ = controls.send(WorkerSignal::Quiet);
        }
        Some("TTIN") => {
            let active = process
                .active
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            tracing::info!(
                identity = %process.identity,
                busy = process.busy(),
                concurrency = process.concurrency,
                active_jobs = active.iter().flatten().count(),
                "native worker task diagnostic"
            );
            for (index, job) in active.iter().enumerate() {
                let Some(job) = job else {
                    continue;
                };
                tracing::info!(
                    worker = index,
                    queue = %job.queue,
                    worker_job_class = %job.kind,
                    job_id = %job.id,
                    "native worker active job"
                );
            }
        }
        Some(signal) => tracing::warn!(signal, "unknown native worker remote signal"),
        None => {}
    }
    Ok(())
}

async fn cleanup_stale_processes(redis: &mut ConnectionManager) -> redis::RedisResult<()> {
    let acquired: Option<String> = redis::cmd("SET")
        .arg("process_cleanup")
        .arg("1")
        .arg("NX")
        .arg("EX")
        .arg(60_u64)
        .query_async(redis)
        .await?;
    if acquired.is_none() {
        return Ok(());
    }
    let processes: Vec<String> = redis::cmd("SMEMBERS")
        .arg("processes")
        .query_async(redis)
        .await?;
    let mut stale = Vec::new();
    for process in processes {
        let exists: bool = redis::cmd("EXISTS")
            .arg(&process)
            .query_async(redis)
            .await?;
        if !exists {
            stale.push(process);
        }
    }
    if !stale.is_empty() {
        let _: u64 = redis::cmd("SREM")
            .arg("processes")
            .arg(stale)
            .query_async(redis)
            .await?;
    }
    Ok(())
}

async fn write_heartbeat(
    redis: &mut ConnectionManager,
    process: &WorkerProcess,
    quiet: bool,
) -> redis::RedisResult<()> {
    let started = Instant::now();
    let _: String = redis::cmd("PING").query_async(redis).await?;
    let rtt_us = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
    let _: () = redis::pipe()
        .atomic()
        .cmd("SET")
        .arg(HEARTBEAT_KEY)
        .arg(Utc::now().timestamp())
        .arg("EX")
        .arg(HEARTBEAT_TTL_SECONDS)
        .ignore()
        .cmd("SADD")
        .arg("queues")
        .arg(process.queues.as_slice())
        .ignore()
        .cmd("SADD")
        .arg("processes")
        .arg(&process.identity)
        .ignore()
        .cmd("HSET")
        .arg(&process.identity)
        .arg("info")
        .arg(&process.info)
        .arg("concurrency")
        .arg(process.concurrency)
        .arg("busy")
        .arg(process.busy())
        .arg("beat")
        .arg(Utc::now().timestamp_millis() as f64 / 1000.0)
        .arg("quiet")
        .arg(if quiet { "true" } else { "false" })
        .arg("rss")
        .arg(crate::support::mastodon::prometheus_exporter::local_server::resident_bytes() / 1024)
        .arg("rtt_us")
        .arg(rtt_us)
        .ignore()
        .cmd("EXPIRE")
        .arg(&process.identity)
        .arg(60_u64)
        .ignore()
        .cmd("EXPIRE")
        .arg(format!("{}:work", process.identity))
        .arg(60_u64)
        .ignore()
        .query_async(redis)
        .await?;
    Ok(())
}

async fn clear_heartbeat(process: &WorkerProcess) -> redis::RedisResult<()> {
    let mut redis = crate::config::redis::connect_sidekiq().await?;
    let _: () = redis::pipe()
        .atomic()
        .cmd("SREM")
        .arg("processes")
        .arg(&process.identity)
        .ignore()
        .cmd("UNLINK")
        .arg(&process.identity)
        .arg(format!("{}:work", process.identity))
        .ignore()
        .query_async(&mut redis)
        .await?;
    Ok(())
}

async fn prometheus_metrics(
    prometheus: PrometheusRuntime,
    pools: Vec<(&'static str, sqlx::PgPool)>,
    process: Arc<WorkerProcess>,
    quiet: watch::Receiver<bool>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let mut redis = None;
    let mut interval = tokio::time::interval(StdDuration::from_secs(30));
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        interval.tick().await;
        prometheus.emit_process("sidekiq");
        prometheus.emit_active_record("sidekiq", &pools);
        prometheus.emit_sidekiq_process(
            process.busy(),
            process.concurrency,
            &process.queue_label,
            &process.identity,
            &process.tag,
            *quiet.borrow(),
        );
        if !prometheus.sidekiq_detailed() {
            continue;
        }
        if redis.is_none() {
            match crate::config::redis::connect_sidekiq().await {
                Ok(connection) => redis = Some(connection),
                Err(error) => {
                    tracing::warn!(%error, "prometheus sidekiq metrics connection failed");
                    continue;
                }
            }
        }
        let result = collect_sidekiq_metrics(
            &prometheus,
            redis.as_mut().expect("prometheus redis connection exists"),
            &process,
        )
        .await;
        if let Err(error) = result {
            redis = None;
            tracing::warn!(%error, "prometheus sidekiq metrics collection failed");
        }
    }
}

async fn collect_sidekiq_metrics(
    prometheus: &PrometheusRuntime,
    redis: &mut ConnectionManager,
    process: &WorkerProcess,
) -> Result<(), jobs::Error> {
    let now = Utc::now();
    let mut queues = process.queues.map(|queue| (queue, 0, 0.0));
    for (queue, backlog, latency) in &mut queues {
        *backlog = jobs::queue_backlog(redis, queue).await?;
        *latency = jobs::queue_latency_seconds(redis, queue, now).await?;
    }
    let stats = jobs::sidekiq_stats(redis).await?;
    prometheus.emit_sidekiq_queues(&queues);
    prometheus.emit_sidekiq_stats(&stats);
    Ok(())
}

async fn schedule(
    runtime: Arc<WorkerRuntime>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let schedules = schedules(runtime.self_destruct);
    let mut redis = connect_sidekiq_with_retry("scheduler").await;
    let mut jitter = QueueRng::new();
    let mut recurring = tokio::time::interval(StdDuration::from_secs(SCHEDULER_POLL_SECONDS));
    recurring.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let scheduled = tokio::time::sleep(scheduled_poll_delay(&mut jitter));
    tokio::pin!(scheduled);
    loop {
        let poll_due = tokio::select! {
            _ = recurring.tick() => false,
            _ = &mut scheduled => true,
        };
        if poll_due {
            loop {
                match jobs::promote_sidekiq_due(&mut redis, Utc::now(), PROMOTE_LIMIT).await {
                    Ok(promoted) if promoted == PROMOTE_LIMIT => {}
                    Ok(_) => break,
                    Err(error) => {
                        tracing::warn!(%error, "native worker scheduled poll failed");
                        redis = connect_sidekiq_with_retry("scheduler").await;
                        break;
                    }
                }
            }
            scheduled
                .as_mut()
                .reset(Instant::now() + scheduled_poll_delay(&mut jitter));
        } else if let Err(error) = enqueue_recurring(&mut redis, &schedules, Utc::now()).await {
            tracing::warn!(%error, "native worker scheduler failed");
            redis = connect_sidekiq_with_retry("scheduler").await;
        }
    }
}

async fn enqueue_recurring(
    redis: &mut ConnectionManager,
    schedules: &[Schedule],
    now: chrono::DateTime<Utc>,
) -> Result<(), jobs::Error> {
    for schedule in schedules {
        let shifted = now.timestamp() - schedule.offset_seconds;
        if shifted.rem_euclid(schedule.interval_seconds) >= SCHEDULER_POLL_SECONDS as i64 {
            continue;
        }
        let slot = shifted.div_euclid(schedule.interval_seconds);
        if !claim_schedule_slot(redis, schedule, slot).await? {
            continue;
        }
        let job = jobs::build(schedule.kind, Value::Array(Vec::new()), now, now);
        jobs::enqueue(redis, "scheduler", &job, now).await?;
    }
    Ok(())
}

fn scheduled_poll_delay(rng: &mut QueueRng) -> StdDuration {
    StdDuration::from_millis(2_500 + rng.index(5_001) as u64)
}

fn schedules(self_destruct: bool) -> Vec<Schedule> {
    if self_destruct {
        return vec![Schedule {
            kind: "Scheduler::SelfDestructScheduler",
            interval_seconds: 60,
            offset_seconds: 0,
        }];
    }
    let random = crate::vendor::secure_random::hex(2);
    let minute = i64::from_str_radix(&random[0..2], 16).unwrap_or(0) % 60;
    let hour_seed = i64::from_str_radix(&random[2..4], 16).unwrap_or(0);
    let daily = |kind, start_hour, hour_count| Schedule {
        kind,
        interval_seconds: 24 * 60 * 60,
        offset_seconds: (start_hour + hour_seed % hour_count) * 60 * 60 + minute * 60,
    };
    vec![
        Schedule {
            kind: "Scheduler::ScheduledStatusesScheduler",
            interval_seconds: 5 * 60,
            offset_seconds: 0,
        },
        Schedule {
            kind: "Scheduler::Trends::RefreshScheduler",
            interval_seconds: 5 * 60,
            offset_seconds: 4 * 60,
        },
        Schedule {
            kind: "Scheduler::Trends::ReviewNotificationsScheduler",
            interval_seconds: 6 * 60 * 60,
            offset_seconds: 0,
        },
        Schedule {
            kind: "Scheduler::IndexingScheduler",
            interval_seconds: 60,
            offset_seconds: 0,
        },
        daily("Scheduler::VacuumScheduler", 3, 3),
        daily("Scheduler::FollowRecommendationsScheduler", 6, 4),
        daily("Scheduler::UserCleanupScheduler", 4, 3),
        daily("Scheduler::IpCleanupScheduler", 3, 3),
        Schedule {
            kind: "Scheduler::PgheroScheduler",
            interval_seconds: 24 * 60 * 60,
            offset_seconds: 0,
        },
        Schedule {
            kind: "Scheduler::InstanceRefreshScheduler",
            interval_seconds: 60 * 60,
            offset_seconds: 0,
        },
        Schedule {
            kind: "Scheduler::AccountsStatusesCleanupScheduler",
            interval_seconds: 60,
            offset_seconds: 0,
        },
        Schedule {
            kind: "Scheduler::SuspendedUserCleanupScheduler",
            interval_seconds: 60,
            offset_seconds: 0,
        },
        Schedule {
            kind: "Scheduler::SoftwareUpdateCheckScheduler",
            interval_seconds: 30 * 60,
            offset_seconds: 0,
        },
        Schedule {
            kind: "Scheduler::AutoCloseRegistrationsScheduler",
            interval_seconds: 60 * 60,
            offset_seconds: 0,
        },
        Schedule {
            kind: "Scheduler::Fasp::FollowRecommendationCleanupScheduler",
            interval_seconds: 24 * 60 * 60,
            offset_seconds: 0,
        },
        Schedule {
            kind: "Scheduler::CollectionItemCleanupScheduler",
            interval_seconds: 60 * 60,
            offset_seconds: 0,
        },
        Schedule {
            kind: "Scheduler::PendingAccountsNotificationScheduler",
            interval_seconds: 60 * 60,
            offset_seconds: 0,
        },
        Schedule {
            kind: "Scheduler::ModerationListSynchronizationScheduler",
            interval_seconds: 6 * 60 * 60,
            offset_seconds: 0,
        },
        Schedule {
            kind: "Scheduler::ServerChecksScheduler",
            interval_seconds: 15 * 60,
            offset_seconds: 0,
        },
    ]
}

async fn claim_schedule_slot(
    redis: &mut ConnectionManager,
    schedule: &Schedule,
    slot: i64,
) -> Result<bool, redis::RedisError> {
    let key = format!("mastodon-rs:scheduler:{}:{slot}", schedule.kind);
    let result: Option<String> = redis::cmd("SET")
        .arg(key)
        .arg("1")
        .arg("NX")
        .arg("EX")
        .arg(schedule.interval_seconds * 2)
        .query_async(redis)
        .await?;
    Ok(result.is_some())
}

async fn consume(
    runtime: Arc<WorkerRuntime>,
    index: usize,
    mut quiet: watch::Receiver<bool>,
    mut shutdown: watch::Receiver<Option<ShutdownDeadlines>>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let mut redis = crate::config::redis::connect_sidekiq().await?;
    let mut queue_rng = QueueRng::new();
    loop {
        if *quiet.borrow_and_update() || shutdown.borrow().is_some() {
            return Ok(());
        }
        let queues = weighted_queue_order(&mut queue_rng);
        let Some((queue, claimed)) = jobs::claim_from(&mut redis, &queues, BLOCK_MILLIS).await?
        else {
            continue;
        };
        if *quiet.borrow_and_update() || shutdown.borrow().is_some() {
            jobs::requeue(&mut redis, &queue, &claimed).await?;
            return Ok(());
        }

        let _busy = runtime.process.begin(index, &queue, &claimed);
        write_work(&mut redis, &runtime.process, index, &queue, &claimed).await;
        let started = Instant::now();
        let mut processing = Box::pin(process_claimed(&runtime, &mut redis, &queue, &claimed));
        let completion = tokio::select! {
            biased;
            deadlines = wait_for_shutdown(&mut shutdown) => Err(deadlines.drain),
            result = &mut processing => Ok(result),
        };
        let deadline = match completion {
            Ok(result) => {
                drop(processing);
                let result = finish_job(&runtime, &mut redis, &queue, &claimed, result).await;
                clear_work(&mut redis, &runtime.process, index).await;
                result?;
                continue;
            }
            Err(deadline) => deadline,
        };
        let result = match finish_before(deadline, processing).await {
            Some(result) => finish_job(&runtime, &mut redis, &queue, &claimed, result).await,
            None => {
                jobs::requeue(&mut redis, &queue, &claimed).await?;
                let job_class = super::mail_delivery_job::sidekiq_job_class(
                    &claimed.job.kind,
                    &claimed.job.payload,
                );
                runtime.prometheus.record_sidekiq(
                    job_class,
                    &queue,
                    false,
                    true,
                    started.elapsed(),
                );
                if let Err(error) = jobs::record_execution(&mut redis, true, Utc::now()).await {
                    tracing::warn!(%error, "sidekiq execution stats update failed");
                }
                tracing::warn!(
                    worker_job_class = job_class,
                    job_id = claimed.job.id,
                    "requeued unfinished job during shutdown"
                );
                Ok(())
            }
        };
        clear_work(&mut redis, &runtime.process, index).await;
        result?;
        return Ok(());
    }
}

async fn write_work(
    redis: &mut ConnectionManager,
    process: &WorkerProcess,
    index: usize,
    queue: &str,
    claimed: &jobs::ClaimedJob,
) {
    let result: redis::RedisResult<()> = redis::pipe()
        .atomic()
        .cmd("HSET")
        .arg(format!("{}:work", process.identity))
        .arg(index)
        .arg(claimed.work_payload(queue, Utc::now()))
        .ignore()
        .cmd("EXPIRE")
        .arg(format!("{}:work", process.identity))
        .arg(60_u64)
        .ignore()
        .query_async(redis)
        .await;
    if let Err(error) = result {
        tracing::warn!(%error, worker = index, "native worker work snapshot failed");
    }
}

async fn clear_work(redis: &mut ConnectionManager, process: &WorkerProcess, index: usize) {
    let result: redis::RedisResult<u64> = redis::cmd("HDEL")
        .arg(format!("{}:work", process.identity))
        .arg(index)
        .query_async(redis)
        .await;
    if let Err(error) = result {
        tracing::warn!(%error, worker = index, "native worker work snapshot cleanup failed");
    }
}

async fn finish_job(
    runtime: &WorkerRuntime,
    redis: &mut ConnectionManager,
    queue: &str,
    claimed: &jobs::ClaimedJob,
    result: Result<ProcessedJob, jobs::Error>,
) -> Result<(), jobs::Error> {
    let job_class =
        super::mail_delivery_job::sidekiq_job_class(&claimed.job.kind, &claimed.job.payload);
    let (success, dead, duration) = match &result {
        Ok(outcome) => (outcome.success, outcome.dead, outcome.duration),
        Err(_) => (false, false, StdDuration::ZERO),
    };
    runtime
        .prometheus
        .record_sidekiq(job_class, queue, success, false, duration);
    if dead {
        runtime.prometheus.record_sidekiq_dead(job_class);
    }
    if let Err(error) = jobs::record_execution(redis, !success, Utc::now()).await {
        tracing::warn!(%error, "sidekiq execution stats update failed");
    }
    result.map(|_| ())
}

fn weighted_queue_order(rng: &mut QueueRng) -> [(&'static str, &'static str); QUEUES.len()] {
    let mut order = [(QUEUES[0].name, QUEUES[0].redis_key); QUEUES.len()];
    let mut selected = [false; QUEUES.len()];
    for slot in &mut order {
        let total = QUEUES
            .iter()
            .enumerate()
            .filter(|(index, _)| !selected[*index])
            .map(|(_, queue)| queue.weight)
            .sum::<usize>();
        let mut choice = rng.index(total);
        for (index, queue) in QUEUES.iter().enumerate() {
            if selected[index] {
                continue;
            }
            if choice < queue.weight {
                *slot = (queue.name, queue.redis_key);
                selected[index] = true;
                break;
            }
            choice -= queue.weight;
        }
    }
    order
}

async fn process_claimed(
    runtime: &WorkerRuntime,
    redis: &mut ConnectionManager,
    queue: &str,
    claimed: &jobs::ClaimedJob,
) -> Result<ProcessedJob, jobs::Error> {
    let started = Instant::now();
    let worker = super::worker(&claimed.job.kind);
    let native_special = claimed.job.kind == super::mail_delivery_job::NATIVE_KIND
        || super::mail_delivery_job::is_active_job_mail(&claimed.job.kind, &claimed.job.payload);
    if worker.is_none() && !native_special {
        jobs::dead_letter(redis, queue, claimed, "unknown native worker", Utc::now()).await?;
        return Ok(ProcessedJob {
            success: false,
            dead: true,
            duration: started.elapsed(),
        });
    }
    if worker.and_then(super::Worker::lock) == Some("until_executing") {
        jobs::release_claimed_unique(redis, queue, claimed).await?;
    }
    let span = tracing::info_span!(
        "job",
        worker_job_class = claimed.job.kind,
        job_id = claimed.job.id,
        activitypub.activity.id = tracing::field::Empty,
        activitypub.activity.type = tracing::field::Empty
    );
    let mut application_redis = runtime.application_redis.clone();
    let result = dispatch(
        runtime,
        &mut application_redis,
        &claimed.job.id,
        &claimed.job.kind,
        &claimed.job.payload,
    )
    .instrument(span)
    .await;
    let duration = started.elapsed();
    let success = result.is_ok();
    let dead = match result {
        Ok(()) => {
            if worker.and_then(super::Worker::lock) == Some("until_executed") {
                jobs::release_claimed_unique(redis, queue, claimed).await?;
            }
            false
        }
        Err(error) if discard_without_retry(&claimed.job.kind, &claimed.job.payload, &error) => {
            if worker.and_then(super::Worker::lock) == Some("until_executed") {
                jobs::release_claimed_unique(redis, queue, claimed).await?;
            }
            false
        }
        Err(error) if claimed.job.attempts >= worker.map(retry_limit).unwrap_or(25) => {
            job_raised(claimed, &error);
            if worker.and_then(super::Worker::lock) == Some("until_executed") {
                jobs::release_claimed_unique(redis, queue, claimed).await?;
            }
            if let Err(failure) =
                retries_exhausted(runtime, &claimed.job.kind, &claimed.job.payload).await
            {
                tracing::error!(
                    worker_job_class = claimed.job.kind,
                    job_id = claimed.job.id,
                    error = %failure,
                    "retries-exhausted handler failed"
                );
            }
            if worker.map(retry_enabled).unwrap_or(true) && worker.map(dead_enabled).unwrap_or(true)
            {
                jobs::dead_letter(redis, queue, claimed, &error.to_string(), Utc::now()).await?;
                true
            } else {
                false
            }
        }
        Err(error) => {
            job_raised(claimed, &error);
            let now = Utc::now();
            jobs::retry(
                redis,
                queue,
                claimed,
                &error.to_string(),
                now + retry_delay(&claimed.job.kind, claimed.job.attempts),
                now,
            )
            .await?;
            false
        }
    };
    Ok(ProcessedJob {
        success,
        dead,
        duration,
    })
}

/// Sidekiq's error handler: a job that raised is logged before it is retried or killed.
fn job_raised(claimed: &jobs::ClaimedJob, error: &AppError) {
    tracing::warn!(
        worker_job_class = claimed.job.kind,
        job_id = claimed.job.id,
        retry_count = claimed.job.attempts,
        %error,
        "Job raised exception"
    );
}

async fn retries_exhausted(runtime: &WorkerRuntime, kind: &str, payload: &Value) -> AppResult<()> {
    if !matches!(
        kind,
        "BackupWorker" | "PostProcessMediaWorker" | "Import::RowWorker"
    ) {
        return Ok(());
    }

    let args = payload.as_array().ok_or_else(|| {
        AppError::Internal("native worker payload is not an argument array".to_owned())
    })?;
    let pool = runtime.database.writing();

    match kind {
        "BackupWorker" => {
            let backend = runtime.activitypub.storage_backend()?;
            let storage = runtime.storage(&backend);
            super::backup_worker::retries_exhausted(pool, &storage, integer(args, 0)?).await
        }
        "PostProcessMediaWorker" => {
            super::post_process_media_worker::retries_exhausted(pool, integer(args, 0)?).await
        }
        _ => super::import::row_worker::retries_exhausted(pool, integer(args, 0)?).await,
    }
}

fn discard_without_retry(kind: &str, payload: &Value, error: &AppError) -> bool {
    matches!(error, AppError::HostValidation(_))
        || kind == super::mail_delivery_job::NATIVE_KIND
            && matches!(error, AppError::Serialization(_))
        || super::mail_delivery_job::is_active_job_mail(kind, payload)
            && matches!(
                error,
                AppError::NotFound | AppError::Serialization(_) | AppError::InvalidParameter(_)
            )
}

fn retry_enabled(worker: super::Worker) -> bool {
    worker
        .options
        .iter()
        .find_map(|(key, value)| {
            (*key == "retry")
                .then_some(match value {
                    super::WorkerOption::Bool(value) => Some(*value),
                    super::WorkerOption::Int(_) => Some(true),
                    _ => None,
                })
                .flatten()
        })
        .unwrap_or(true)
}

fn retry_limit(worker: super::Worker) -> u32 {
    worker
        .options
        .iter()
        .find_map(|(key, value)| {
            (*key == "retry")
                .then(|| match value {
                    super::WorkerOption::Bool(true) => Some(25),
                    super::WorkerOption::Bool(false) => Some(0),
                    super::WorkerOption::Int(value) => u32::try_from(*value).ok(),
                    _ => None,
                })
                .flatten()
        })
        .unwrap_or(25)
}

fn dead_enabled(worker: super::Worker) -> bool {
    worker
        .options
        .iter()
        .find_map(|(key, value)| {
            (*key == "dead")
                .then_some(match value {
                    super::WorkerOption::Bool(value) => Some(*value),
                    _ => None,
                })
                .flatten()
        })
        .unwrap_or(true)
}

fn retry_delay(kind: &str, attempt: u32) -> Duration {
    if matches!(
        kind,
        "ActivityPub::DeliveryWorker" | "ActivityPub::LowPriorityDeliveryWorker"
    ) {
        let random = crate::vendor::secure_random::hex(4);
        let fraction = u32::from_str_radix(&random, 16).unwrap_or(0) as f64 / u32::MAX as f64;
        let jitter = super::activitypub::delivery_worker::max_jitter(attempt) * fraction;
        let seconds = super::activitypub::delivery_worker::retry_delay(attempt, jitter);
        return Duration::milliseconds((seconds * 1_000.0) as i64);
    }
    let seconds = if matches!(
        kind,
        "FetchReplyWorker"
            | "TaggedCollectionResolveWorker"
            | "ThreadResolveWorker"
            | "MentionResolveWorker"
            | "RedownloadHeaderWorker"
            | "RedownloadMediaWorker"
            | "RedownloadAvatarWorker"
            | "RemoteAccountRefreshWorker"
            | "ActivityPub::FetchRepliesWorker"
            | "ActivityPub::ProcessFeaturedItemWorker"
            | "ActivityPub::VerifyFeaturedItemWorker"
            | "ActivityPub::RefetchAndVerifyQuoteWorker"
            | "ActivityPub::FetchAllRepliesWorker"
    ) {
        let power = (attempt as f64).powi(4);
        15.0 + 10.0 * power + random_fraction((10.0 * power) as u64)
    } else {
        let power = (attempt as f64).powi(4);
        15.0 + power + random_fraction(10 * (attempt as u64 + 1))
    };
    Duration::milliseconds((seconds * 1_000.0) as i64)
}

fn random_fraction(range: u64) -> f64 {
    if range == 0 {
        return 0.0;
    }
    let value = u64::from_str_radix(&crate::vendor::secure_random::hex(8), 16).unwrap_or(0);
    (value % range) as f64
}

fn deliverer(runtime: &WorkerRuntime) -> super::activitypub::delivery_worker::Deliverer<'_> {
    super::activitypub::delivery_worker::Deliverer {
        renderer: &runtime.activitypub.renderer,
        environment: &runtime.activitypub.environment,
        disable_followers_synchronization: crate::config::env::is_true(
            &runtime.env,
            "DISABLE_FOLLOWERS_SYNCHRONIZATION",
        ),
    }
}

async fn dispatch(
    runtime: &WorkerRuntime,
    redis: &mut ConnectionManager,
    job_id: &str,
    kind: &str,
    payload: &Value,
) -> AppResult<()> {
    let pool = runtime.database.writing();
    let mail_payload = if kind == super::mail_delivery_job::NATIVE_KIND {
        Some(super::mail_delivery_job::Payload::deserialize(payload)?)
    } else if super::mail_delivery_job::is_active_job_mail(kind, payload) {
        Some(super::mail_delivery_job::decode_active_job_mail(pool, kind, payload).await?)
    } else {
        None
    };
    if let Some(payload) = mail_payload {
        return super::mail_delivery_job::perform(
            &mut super::mail_delivery_job::Context {
                pool,
                redis,
                renderer: &runtime.activitypub.renderer,
                delivery: &runtime.delivery,
                secret_key_base: &runtime.secret_key_base,
                local_domain: &runtime.local_domain,
                rails_root: &runtime.rails_root,
                logo_url: &runtime.logo_url,
                vite: &runtime.vite,
                settings: &runtime.activitypub.settings,
                omniauth_only: runtime.omniauth_only,
                sso_account_sign_up: runtime.sso_account_sign_up.as_deref(),
            },
            &payload,
            Utc::now(),
        )
        .await;
    }
    let args = payload.as_array().ok_or_else(|| {
        AppError::Internal("native worker payload is not an argument array".to_owned())
    })?;
    macro_rules! with_activitypub_storage {
        (|$context:ident, $storage:ident| $body:block) => {{
            let JobClock { now, date, .. } = JobClock::now();
            let loader = runtime.activitypub.loader(&date);
            let mut $context = runtime
                .activitypub
                .context(pool, redis, &loader, &date, now);
            let backend = runtime.activitypub.storage_backend()?;
            let $storage = runtime.storage(&backend);
            $body
        }};
    }
    macro_rules! with_delete_storage {
        (|$context:ident, $storage:ident| $body:block) => {{
            let backend = runtime.activitypub.storage_backend()?;
            let $storage = runtime.storage(&backend);
            let mut $context = crate::app::services::delete_account_service::Context {
                pool,
                redis,
                ap_ctx: &runtime.activitypub.renderer.ctx,
                now: Utc::now(),
            };
            $body
        }};
    }
    macro_rules! with_payload_context {
        (|$payloads:ident| $body:block) => {{
            let JobClock { date, created, .. } = JobClock::now();
            let loader = runtime.activitypub.loader(&date);
            let $payloads = crate::app::serializers::ap_hydrate::PayloadContext {
                loader: &loader,
                authorized_fetch_mode: runtime
                    .activitypub
                    .authorized_fetch_mode(pool, redis)
                    .await?,
                created: &created,
            };
            $body
        }};
    }
    macro_rules! with_verifier_storage {
        (|$context:ident, $storage:ident, $verifier:ident| $body:block) => {{
            let JobClock { now, date, .. } = JobClock::now();
            let loader = runtime.activitypub.loader(&date);
            let mut $context = runtime
                .activitypub
                .context(pool, redis, &loader, &date, now);
            let $verifier =
                crate::app::services::activitypub_process_activity_service::DatabaseActorVerifier {
                    pool,
                    uris: &runtime.activitypub.renderer.ctx.uris,
                    tag_manager: &runtime.activitypub.renderer.tag_manager,
                    ostatus: &runtime.activitypub.renderer.ctx.ostatus,
                    loader: &loader,
                    now,
                };
            let backend = runtime.activitypub.storage_backend()?;
            let $storage = runtime.storage(&backend);
            $body
        }};
    }
    match kind {
        "Scheduler::AccountsStatusesCleanupScheduler" => {
            super::scheduler::accounts_statuses_cleanup_scheduler::perform(
                pool,
                redis,
                QUEUES
                    .iter()
                    .find_map(|queue| (queue.name == "push").then_some(queue.weight))
                    .unwrap_or(1) as i64,
                Utc::now(),
            )
            .await
        }
        "Scheduler::AutoCloseRegistrationsScheduler" => {
            super::scheduler::auto_close_registrations_scheduler::perform(
                &mut super::scheduler::auto_close_registrations_scheduler::Context {
                    pool,
                    redis,
                    env: &runtime.env,
                    settings: &runtime.activitypub.settings,
                    now: Utc::now(),
                },
            )
            .await
            .map(|_| ())
        }
        "Scheduler::PendingAccountsNotificationScheduler" => {
            super::scheduler::pending_accounts_notification_scheduler::perform(pool, redis).await
        }
        "Scheduler::ModerationListSynchronizationScheduler" => {
            super::scheduler::moderation_list_synchronization_scheduler::perform(
                &super::scheduler::moderation_list_synchronization_scheduler::Context {
                    pool,
                    environment: &runtime.activitypub.environment,
                    enabled: crate::support::mastodon::feature::moderation_subscriptions_enabled(
                        runtime.activitypub.config.experimental_features.as_deref(),
                    ),
                    limited_federation_mode: runtime.activitypub.config.limited_federation_mode,
                },
                redis,
            )
            .await
        }
        "Scheduler::ServerChecksScheduler" => {
            let config = crate::models::admin_server_check::Config::resolve(
                &runtime.env,
                runtime.activitypub.environment.clone(),
            );
            let backend = runtime.activitypub.storage_backend();
            let context = crate::models::admin_server_check::Context {
                pool,
                storage: backend
                    .as_ref()
                    .map(|store| runtime.storage(store))
                    .map_err(|error| error.to_string()),
                binaries: &runtime.activitypub.binaries,
                config: &config,
            };
            super::scheduler::server_checks_scheduler::perform(&context).await
        }
        "Scheduler::CollectionItemCleanupScheduler" => {
            super::scheduler::collection_item_cleanup_scheduler::perform(pool, Utc::now()).await
        }
        "Scheduler::Fasp::FollowRecommendationCleanupScheduler" => {
            let features = crate::support::mastodon::feature::enabled_features(
                runtime.activitypub.config.experimental_features.as_deref(),
            );
            super::scheduler::fasp_follow_recommendation_cleanup_scheduler::perform(
                pool,
                crate::support::mastodon::feature::feature_enabled("fasp", &features),
                Utc::now(),
            )
            .await
        }
        "Scheduler::FollowRecommendationsScheduler" => {
            super::scheduler::follow_recommendations_scheduler::perform(pool).await
        }
        "Scheduler::IndexingScheduler" => {
            super::scheduler::indexing_scheduler::perform(pool, redis, &runtime.elasticsearch)
                .await
                .map_err(|error| AppError::Internal(error.to_string()))
        }
        "Scheduler::InstanceRefreshScheduler" => {
            super::scheduler::instance_refresh_scheduler::perform(pool, &runtime.elasticsearch)
                .await
                .map(|_| ())
                .map_err(|error| AppError::Internal(error.to_string()))
        }
        "Scheduler::IpCleanupScheduler" => {
            super::scheduler::ip_cleanup_scheduler::perform(pool, redis, &runtime.env, Utc::now())
                .await
        }
        "Scheduler::PgheroScheduler" => {
            super::scheduler::pghero_scheduler::perform(pool, Utc::now()).await
        }
        "Scheduler::RepairRemoteCollectionsScheduler" => {
            let JobClock { now, date, .. } = JobClock::now();
            let loader = runtime.activitypub.loader(&date);
            let mut context = runtime
                .activitypub
                .context(pool, redis, &loader, &date, now);
            let backend = runtime.activitypub.storage_backend()?;
            let storage = runtime.storage(&backend);
            super::scheduler::repair_remote_collections_scheduler::perform(&mut context, &storage)
                .await
        }
        "Scheduler::ScheduledStatusesScheduler" => {
            super::scheduler::scheduled_statuses_scheduler::perform(pool, redis, Utc::now()).await
        }
        "Scheduler::SelfDestructScheduler" => {
            let JobClock { now, date, created } = JobClock::now();
            let loader = runtime.activitypub.loader(&date);
            let payloads = crate::app::serializers::ap_hydrate::PayloadContext {
                loader: &loader,
                authorized_fetch_mode: runtime
                    .activitypub
                    .authorized_fetch_mode(pool, redis)
                    .await?,
                created: &created,
            };
            super::scheduler::self_destruct_scheduler::perform(
                &mut super::scheduler::self_destruct_scheduler::Context {
                    pool,
                    redis,
                    renderer: &runtime.activitypub.renderer,
                    payloads: &payloads,
                    self_destruct: runtime.self_destruct,
                    local_domain: &runtime.local_domain,
                    now,
                },
            )
            .await
        }
        "Scheduler::SoftwareUpdateCheckScheduler" => {
            let date = JobClock::now().date;
            super::scheduler::software_update_check_scheduler::perform(
                pool,
                redis,
                &runtime.activitypub.config.software_update_url,
                &crate::support::version::to_s_from_env(&runtime.env),
                &date,
                &runtime.activitypub.environment,
            )
            .await
        }
        "Scheduler::SuspendedUserCleanupScheduler" => {
            super::scheduler::suspended_user_cleanup_scheduler::perform(pool, redis, Utc::now())
                .await
        }
        "Scheduler::Trends::RefreshScheduler" => {
            let trendable_by_default = runtime
                .activitypub
                .settings
                .read_bool(pool, redis, "trendable_by_default")
                .await?;
            super::scheduler::trends_refresh_scheduler::perform(
                pool,
                redis,
                Utc::now(),
                trendable_by_default,
            )
            .await
        }
        "Scheduler::Trends::ReviewNotificationsScheduler" => {
            let enabled = runtime
                .activitypub
                .settings
                .read_bool(pool, redis, "trends")
                .await?;
            let trendable_by_default = runtime
                .activitypub
                .settings
                .read_bool(pool, redis, "trendable_by_default")
                .await?;
            super::scheduler::trends_review_notifications_scheduler::perform(
                pool,
                redis,
                Utc::now(),
                enabled,
                trendable_by_default,
                trendable_by_default,
            )
            .await
            .map(|_| ())
        }
        "Scheduler::UserCleanupScheduler" => {
            super::scheduler::user_cleanup_scheduler::perform(pool, redis, Utc::now()).await
        }
        "Scheduler::VacuumScheduler" => {
            let backend = runtime.activitypub.storage_backend()?;
            super::scheduler::vacuum_scheduler::perform(
                &mut super::scheduler::vacuum_scheduler::Context {
                    pool,
                    redis,
                    options: &runtime.paperclip,
                    env: &runtime.env,
                    backend: &backend,
                    settings: &runtime.activitypub.settings,
                    now: Utc::now(),
                },
            )
            .await
        }
        "ActivityPub::AccountRawDistributionWorker" => {
            super::activitypub::account_raw_distribution_worker::perform(
                pool,
                redis,
                string(args, 0)?,
                integer(args, 1)?,
                &optional_strings(args, 2)?,
            )
            .await
        }
        "ActivityPub::CollectionRawDistributionWorker" => {
            super::activitypub::collection_raw_distribution_worker::perform(
                pool,
                redis,
                string(args, 0)?,
                integer(args, 1)?,
                &optional_strings(args, 2)?,
            )
            .await
        }
        "ActivityPub::DeliveryWorker" | "ActivityPub::LowPriorityDeliveryWorker" => {
            let options = super::activitypub::delivery_worker::Options::from_value(args.get(3));
            super::activitypub::delivery_worker::perform(
                pool,
                redis,
                deliverer(runtime),
                super::activitypub::delivery_worker::Delivery {
                    body: string(args, 0)?,
                    source_account_id: integer(args, 1)?,
                    inbox_url: string(args, 2)?,
                    options: &options,
                },
                Utc::now(),
            )
            .await
        }
        "ActivityPub::DistributePollUpdateWorker" => with_payload_context!(|payloads| {
            super::activitypub::distribute_poll_update_worker::perform(
                pool,
                redis,
                &runtime.activitypub.renderer,
                &payloads,
                integer(args, 0)?,
                Utc::now(),
            )
            .await
        }),
        "ActivityPub::DistributionWorker" => with_payload_context!(|payloads| {
            super::activitypub::distribution_worker::perform(
                pool,
                redis,
                &runtime.activitypub.renderer,
                &payloads,
                integer(args, 0)?,
                Utc::now(),
            )
            .await
        }),
        "ActivityPub::FeatureRequestWorker" => with_payload_context!(|payloads| {
            super::activitypub::feature_request_worker::perform(
                pool,
                redis,
                &runtime.activitypub.renderer,
                &payloads,
                integer(args, 0)?,
            )
            .await
        }),
        "ActivityPub::FetchAllRepliesWorker" => with_activitypub_storage!(|context, _storage| {
            let options = replies_options(args.get(1));
            super::activitypub::fetch_all_replies_worker::perform(
                &mut context,
                integer(args, 0)?,
                &options,
                job_id,
                None,
            )
            .await
            .map(|_| ())
        }),
        "ActivityPub::FetchRepliesWorker" => with_activitypub_storage!(|context, _storage| {
            let options = replies_options(args.get(2));
            super::activitypub::fetch_replies_worker::perform(
                &mut context,
                integer(args, 0)?,
                argument(args, 1)?,
                &options,
                None,
            )
            .await
        }),
        "ActivityPub::FollowersSynchronizationWorker" => {
            with_activitypub_storage!(|context, _storage| {
                super::activitypub::followers_synchronization_worker::perform(
                    &mut context,
                    integer(args, 0)?,
                    string(args, 1)?,
                    optional_string(args, 2)?,
                    None,
                )
                .await
            })
        }
        "ActivityPub::MoveDistributionWorker" => with_payload_context!(|payloads| {
            super::activitypub::move_distribution_worker::perform(
                pool,
                redis,
                &runtime.activitypub.renderer,
                &payloads,
                integer(args, 0)?,
            )
            .await
        }),
        "ActivityPub::MigratedFollowDeliveryWorker" => {
            let options = super::activitypub::delivery_worker::Options::from_value(args.get(4));
            super::activitypub::migrated_follow_delivery_worker::perform(
                pool,
                redis,
                deliverer(runtime),
                super::activitypub::delivery_worker::Delivery {
                    body: string(args, 0)?,
                    source_account_id: integer(args, 1)?,
                    inbox_url: string(args, 2)?,
                    options: &options,
                },
                integer(args, 3)?,
                Utc::now(),
            )
            .await
        }
        "ActivityPub::PostUpgradeWorker" => {
            super::activitypub::post_upgrade_worker::perform(pool, string(args, 0)?).await
        }
        "ActivityPub::ProcessFeaturedItemWorker" => {
            with_activitypub_storage!(|context, storage| {
                super::activitypub::process_featured_item_worker::perform(
                    &mut context,
                    &storage,
                    integer(args, 0)?,
                    argument(args, 1)?,
                    optional_i32(args, 2)?,
                    optional_string(args, 3)?,
                )
                .await
                .map(|_| ())
            })
        }
        "ActivityPub::ProcessingWorker" => with_verifier_storage!(|context, storage, verifier| {
            super::activitypub::processing_worker::perform(
                &verifier,
                &mut context,
                &storage,
                integer(args, 0)?,
                string(args, 1)?,
                optional_integer(args, 2)?,
                optional_string(args, 3)?.unwrap_or("Account"),
            )
            .await
            .map(|_| ())
        }),
        "ActivityPub::QuoteRefreshWorker" => {
            with_verifier_storage!(|context, storage, verifier| {
                super::activitypub::quote_refresh_worker::perform(
                    &verifier,
                    &mut context,
                    &storage,
                    integer(args, 0)?,
                    None,
                )
                .await
            })
        }
        "ActivityPub::QuoteRequestWorker" => with_payload_context!(|payloads| {
            super::activitypub::quote_request_worker::perform(
                pool,
                redis,
                &runtime.activitypub.renderer,
                &payloads,
                integer(args, 0)?,
                Utc::now(),
            )
            .await
        }),
        "ActivityPub::RefetchAndVerifyQuoteWorker" => {
            with_verifier_storage!(|context, storage, verifier| {
                let options = option_value(args, 2);
                super::activitypub::refetch_and_verify_quote_worker::perform(
                    &verifier,
                    &mut context,
                    &storage,
                    integer(args, 0)?,
                    string(args, 1)?,
                    options
                        .and_then(|value| value.get("approval_uri"))
                        .and_then(Value::as_str),
                    options
                        .and_then(|value| value.get("request_id"))
                        .and_then(Value::as_str),
                )
                .await
            })
        }
        "ActivityPub::RawDistributionWorker" => {
            super::activitypub::raw_distribution_worker::perform(
                pool,
                redis,
                string(args, 0)?,
                integer(args, 1)?,
                &optional_strings(args, 2)?,
            )
            .await
        }
        "ActivityPub::StatusUpdateDistributionWorker" => with_payload_context!(|payloads| {
            super::activitypub::status_update_distribution_worker::perform(
                pool,
                redis,
                &runtime.activitypub.renderer,
                &payloads,
                integer(args, 0)?,
                option_value(args, 1)
                    .and_then(|value| value.get("updated_at"))
                    .and_then(parse_naive_datetime),
                Utc::now(),
            )
            .await
        }),
        "ActivityPub::SynchronizeFeaturedCollectionWorker" => {
            with_verifier_storage!(|context, storage, verifier| {
                let options =
                    super::activitypub::synchronize_featured_collection_worker::options_from(
                        args.get(1),
                    );
                super::activitypub::synchronize_featured_collection_worker::perform(
                    &verifier,
                    &mut context,
                    &storage,
                    integer(args, 0)?,
                    &options,
                    None,
                )
                .await
            })
        }
        "ActivityPub::SynchronizeFeaturedCollectionsCollectionWorker" => {
            with_activitypub_storage!(|context, _storage| {
                super::activitypub::synchronize_featured_collections_collection_worker::perform(
                    &mut context,
                    integer(args, 0)?,
                    optional_string(args, 1)?,
                    None,
                )
                .await
            })
        }
        "ActivityPub::SynchronizeFeaturedTagsCollectionWorker" => {
            with_activitypub_storage!(|context, _storage| {
                super::activitypub::synchronize_featured_tags_collection_worker::perform(
                    &mut context,
                    integer(args, 0)?,
                    string(args, 1)?,
                    None,
                )
                .await
            })
        }
        "ActivityPub::UpdateDistributionWorker" => with_payload_context!(|payloads| {
            super::activitypub::update_distribution_worker::perform(
                pool,
                redis,
                &runtime.activitypub.renderer,
                &payloads,
                integer(args, 0)?,
                &runtime.local_domain,
                option_value(args, 1).and_then(|value| value.get("sign_with")),
            )
            .await
        }),
        "ActivityPub::VerifyFeaturedItemWorker" => {
            with_activitypub_storage!(|context, storage| {
                super::activitypub::verify_featured_item_worker::perform(
                    &mut context,
                    &storage,
                    integer(args, 0)?,
                    optional_string(args, 1)?,
                    optional_string(args, 2)?,
                )
                .await
            })
        }
        "AccountDeletionWorker" => with_delete_storage!(|context, storage| {
            super::account_deletion_worker::perform(
                &mut context,
                &storage,
                integer(args, 0)?,
                super::account_deletion_worker::Arguments::from_options(args.get(1)),
            )
            .await
        }),
        "AccountMergingWorker" => {
            let backend = runtime.activitypub.storage_backend()?;
            let storage = runtime.storage(&backend);
            super::account_merging_worker::perform(pool, redis, &storage, integer(args, 0)?).await
        }
        "AccountRefreshWorker" => with_activitypub_storage!(|context, storage| {
            super::account_refresh_worker::perform(
                &mut context,
                &storage,
                integer(args, 0)?,
                Utc::now().timestamp(),
                args.get(1)
                    .and_then(Value::as_object)
                    .and_then(|options| options.get("request_id"))
                    .and_then(Value::as_str),
            )
            .await
        }),
        "Admin::AccountDeletionWorker" => with_delete_storage!(|context, storage| {
            super::admin::account_deletion_worker::perform(
                &mut context,
                &storage,
                integer(args, 0)?,
            )
            .await
        }),
        "Admin::DistributeAnnouncementNotificationWorker" => {
            super::admin::distribute_announcement_notification_worker::perform(
                pool,
                redis,
                integer(args, 0)?,
                crate::config::i18n::default_locale(&runtime.env),
            )
            .await
        }
        "Admin::DistributeTermsOfServiceNotificationWorker" => {
            super::admin::distribute_terms_of_service_notification_worker::perform(
                pool,
                redis,
                integer(args, 0)?,
                crate::config::i18n::default_locale(&runtime.env),
            )
            .await
        }
        "Admin::DomainPurgeWorker" => with_delete_storage!(|context, storage| {
            super::admin::domain_purge_worker::perform(&mut context, &storage, string(args, 0)?)
                .await
        }),
        "Admin::SuspensionWorker" | "Admin::UnsuspensionWorker" => {
            let JobClock { now, date, created } = JobClock::now();
            let loader = runtime.activitypub.loader(&date);
            let payload_context = crate::app::serializers::ap_hydrate::PayloadContext {
                loader: &loader,
                authorized_fetch_mode: runtime
                    .activitypub
                    .authorized_fetch_mode(pool, redis)
                    .await?,
                created: &created,
            };
            let mut context = runtime
                .activitypub
                .context(pool, redis, &loader, &date, now);
            let backend = runtime.activitypub.storage_backend()?;
            let storage = runtime.storage(&backend);
            let account_id = integer(args, 0)?;
            let renderer = &runtime.activitypub.renderer;
            let signed_in_since = (now
                - chrono::Duration::days(crate::models::user::active_duration_days()))
            .naive_utc();
            if kind == "Admin::SuspensionWorker" {
                super::admin::suspension_worker::perform(
                    &mut context,
                    &storage,
                    account_id,
                    renderer,
                    &payload_context,
                    &runtime.local_domain,
                    signed_in_since,
                )
                .await
            } else {
                super::admin::unsuspension_worker::perform(
                    &mut context,
                    &storage,
                    account_id,
                    renderer,
                    &payload_context,
                    &runtime.local_domain,
                    signed_in_since,
                )
                .await
            }
        }
        "AfterUnallowDomainWorker" => with_delete_storage!(|context, storage| {
            super::after_unallow_domain_worker::perform(&mut context, &storage, string(args, 0)?)
                .await
        }),
        "AfterAccountDomainBlockWorker" => {
            super::after_account_domain_block_worker::perform(
                pool,
                redis,
                integer(args, 0)?,
                string(args, 1)?,
                &runtime.activitypub.renderer.ctx,
            )
            .await
        }
        "AddToPublicStatusesIndexWorker" => super::add_to_public_statuses_index_worker::perform(
            pool,
            redis,
            &runtime.elasticsearch,
            integer(args, 0)?,
        )
        .await
        .map_err(|error| AppError::Internal(error.to_string())),
        "Admin::EmailSubscriptionsPurgeWorker" => {
            super::admin::email_subscriptions_purge_worker::perform(pool).await
        }
        "AuthorizeFollowWorker" => {
            super::authorize_follow_worker::perform(
                pool,
                redis,
                &runtime.activitypub.renderer,
                integer(args, 0)?,
                integer(args, 1)?,
            )
            .await
        }
        "BackupWorker" => {
            let backup_id = integer(args, 0)?;
            let locale: Option<String> = sqlx::query_scalar(
                "SELECT users.locale FROM users JOIN backups ON backups.user_id = users.id \
                 WHERE backups.id = $1",
            )
            .bind(backup_id)
            .fetch_optional(pool)
            .await?
            .flatten();
            let locale = locale
                .filter(|value| !is_blank(value))
                .unwrap_or_else(|| crate::config::i18n::default_locale(&runtime.env).to_owned());
            let archive_id = format!(
                "archive-{}-{}",
                Utc::now().format("%Y%m%d%H%M%S"),
                crate::vendor::secure_random::hex(16)
            );
            let backend = runtime.activitypub.storage_backend()?;
            let storage = runtime.storage(&backend);
            super::backup_worker::perform(
                pool,
                redis,
                &storage,
                backup_id,
                &runtime.activitypub.renderer,
                &archive_id,
                &locale,
            )
            .await
        }
        "BlockWorker" => {
            super::block_worker::perform(pool, redis, integer(args, 0)?, integer(args, 1)?).await
        }
        "BootstrapTimelineWorker" => {
            let root_url = runtime.activitypub.renderer.ctx.routes.root_url();
            super::bootstrap_timeline_worker::perform(
                pool,
                redis,
                &runtime.activitypub.config,
                integer(args, 0)?,
                Some(&root_url),
                &runtime.activitypub.renderer.ctx,
            )
            .await
        }
        "BulkImportWorker" => with_payload_context!(|payload_context| {
            let root_url = runtime.activitypub.renderer.ctx.routes.root_url();
            super::bulk_import_worker::perform(
                &mut crate::app::services::bulk_import_service::Context {
                    pool,
                    redis,
                    config: &runtime.activitypub.config,
                    local_domain: &runtime.local_domain,
                    root_url: Some(&root_url),
                    renderer: &runtime.activitypub.renderer,
                    payload_context: &payload_context,
                },
                integer(args, 0)?,
            )
            .await
        }),
        "DeleteMuteWorker" => {
            super::delete_mute_worker::perform(pool, redis, integer(args, 0)?).await
        }
        "DistributionWorker" => {
            super::distribution_worker::perform(
                pool,
                redis,
                &runtime.activitypub.renderer,
                integer(args, 0)?,
                &distribution_options(args.get(1)),
            )
            .await
        }
        "DomainBlockWorker" => with_delete_storage!(|context, storage| {
            super::domain_block_worker::perform(
                &mut context,
                &storage,
                integer(args, 0)?,
                optional_boolean(args, 1)?.unwrap_or(false),
            )
            .await
        }),
        "DomainClearMediaWorker" => {
            let backend = runtime.activitypub.storage_backend()?;
            super::domain_clear_media_worker::perform(
                pool,
                integer(args, 0)?,
                &runtime.paperclip,
                &backend,
                &runtime.env,
            )
            .await
        }
        "EmailDistributionWorker" => {
            super::email_distribution_worker::perform(
                &mut super::email_distribution_worker::Context {
                    pool,
                    redis,
                    configured: runtime.email_subscriptions_configured,
                    settings: &runtime.activitypub.settings,
                },
                integer(args, 0)?,
            )
            .await
        }
        "FilteredNotificationCleanupWorker" => {
            super::filtered_notification_cleanup_worker::perform(
                pool,
                integer(args, 0)?,
                &integers(args, 1)?,
            )
            .await
        }
        "FetchReplyWorker" => with_verifier_storage!(|context, storage, verifier| {
            let options = option_value(args, 1);
            let prefetched = options
                .and_then(|value| value.get("prefetched_body"))
                .map(|value| match value {
                    Value::String(value) => value.clone(),
                    value => serde_json::to_string(value).unwrap_or_default(),
                });
            super::fetch_reply_worker::perform(
                &verifier,
                &mut context,
                &storage,
                string(args, 0)?,
                prefetched.as_deref(),
                options
                    .and_then(|value| value.get("request_id"))
                    .and_then(Value::as_str),
                options
                    .and_then(|value| value.get("batch_id"))
                    .and_then(Value::as_str)
                    .map(|batch_id| super::fetch_reply_worker::BatchJob {
                        batch_id,
                        jid: job_id,
                    }),
            )
            .await
        }),
        "Fasp::AccountSearchWorker" => with_activitypub_storage!(|context, storage| {
            let features = crate::support::mastodon::feature::enabled_features(
                runtime.activitypub.config.experimental_features.as_deref(),
            );
            super::fasp::account_search_worker::perform(
                &mut context,
                &storage,
                string(args, 0)?,
                crate::support::mastodon::feature::feature_enabled("fasp", &features),
                Utc::now(),
            )
            .await
        }),
        kind @ ("Fasp::AnnounceAccountLifecycleEventWorker"
        | "Fasp::AnnounceContentLifecycleEventWorker") => {
            super::fasp::announce_account_lifecycle_event_worker::perform(
                pool,
                redis,
                &runtime.activitypub.environment,
                fasp_lifecycle_category(kind).expect("matched lifecycle worker"),
                string(args, 0)?,
                string(args, 1)?,
                Utc::now(),
            )
            .await
        }
        "Fasp::AnnounceTrendWorker" => {
            super::fasp::announce_trend_worker::perform(
                pool,
                redis,
                &runtime.activitypub.environment,
                integer(args, 0)?,
                string(args, 1)?,
                Utc::now(),
            )
            .await
        }
        "Fasp::BackfillWorker" => {
            super::fasp::backfill_worker::perform(
                pool,
                redis,
                &runtime.activitypub.environment,
                &runtime.activitypub.renderer.ctx.uris,
                integer(args, 0)?,
                Utc::now(),
            )
            .await
        }
        "Fasp::FollowRecommendationWorker" => with_activitypub_storage!(|context, storage| {
            let features = crate::support::mastodon::feature::enabled_features(
                runtime.activitypub.config.experimental_features.as_deref(),
            );
            super::fasp::follow_recommendation_worker::perform(
                &mut context,
                &storage,
                integer(args, 0)?,
                crate::support::mastodon::feature::feature_enabled("fasp", &features),
                Utc::now(),
            )
            .await
        }),
        "CacheBusterWorker" => {
            let date = JobClock::now().date;
            let config = crate::config::cache_buster::CacheBusterConfig::from_env(&runtime.env);
            super::cache_buster_worker::perform(
                crate::app::lib::cache_buster::CacheBuster::new(&config),
                crate::app::lib::request_pool::RequestPool::current(),
                &runtime.activitypub.environment,
                &runtime.activitypub.renderer.ctx.assets,
                &runtime.activitypub.renderer.ctx.routes,
                &date,
                string(args, 0)?,
            )
            .await
            .map(|_| ())
            .map_err(|error| AppError::Internal(format!("{error:?}")))
        }
        "FeedInsertWorker" => {
            super::feed_insert_worker::perform(
                &runtime.database,
                redis,
                &runtime.activitypub.renderer,
                integer(args, 0)?,
                integer(args, 1)?,
                optional_string(args, 2)?,
                update_option(args, 3)?,
            )
            .await
        }
        "GenerateAnnualReportWorker" => {
            super::generate_annual_report_worker::perform(
                &runtime.database,
                redis,
                integer(args, 0)?,
                i32::try_from(integer(args, 1)?)
                    .map_err(|_| AppError::Internal("year is outside i32".to_owned()))?,
            )
            .await
        }
        "Import::RowWorker" => {
            let JobClock { now, date, created } = JobClock::now();
            let loader = runtime.activitypub.loader(&date);
            let payload_context = crate::app::serializers::ap_hydrate::PayloadContext {
                loader: &loader,
                authorized_fetch_mode: runtime
                    .activitypub
                    .authorized_fetch_mode(pool, redis)
                    .await?,
                created: &created,
            };
            let mut context = runtime
                .activitypub
                .context(pool, redis, &loader, &date, now);
            let verifier =
                crate::app::services::activitypub_process_activity_service::DatabaseActorVerifier {
                    pool,
                    uris: &runtime.activitypub.renderer.ctx.uris,
                    tag_manager: &runtime.activitypub.renderer.tag_manager,
                    ostatus: &runtime.activitypub.renderer.ctx.ostatus,
                    loader: &loader,
                    now,
                };
            let backend = runtime.activitypub.storage_backend()?;
            let storage = runtime.storage(&backend);
            super::import::row_worker::perform(
                &verifier,
                &mut context,
                &storage,
                integer(args, 0)?,
                &runtime.activitypub.renderer,
                &payload_context,
            )
            .await
        }
        "LinkCrawlWorker" => {
            let JobClock { now, date, .. } = JobClock::now();
            let locales = crate::app::lib::link_details_extractor::SupportedLocales::new(
                crate::config::i18n::AVAILABLE_LOCALES
                    .iter()
                    .map(|locale| (*locale).to_owned()),
            );
            let backend = runtime.activitypub.storage_backend()?;
            let storage = runtime.storage(&backend);
            super::link_crawl_worker::perform(
                &mut crate::app::services::fetch_link_card_service::Context {
                    pool,
                    locales: &locales,
                    redis,
                    storage: &storage,
                    tag_manager: &runtime.activitypub.renderer.tag_manager,
                    uris: &runtime.activitypub.renderer.ctx.uris,
                    default_locale: crate::config::i18n::default_locale(&runtime.env),
                    user_agent_base: &runtime.activitypub.environment.user_agent,
                    date: &date,
                    environment: &runtime.activitypub.environment,
                    now,
                },
                integer(args, 0)?,
                optional_string(args, 1)?,
            )
            .await
        }
        "LocalNotificationWorker" => super::local_notification_worker::perform(
            pool,
            redis,
            &runtime.activitypub.renderer,
            integer(args, 0)?,
            super::local_notification_worker::Activity {
                id: integer(args, 1)?,
                class_name: string(args, 2)?,
                declared_type: optional_string(args, 3)?,
            },
            super::local_notification_worker::Arguments::from_options(args.get(4)),
            Utc::now(),
        )
        .await
        .map(|_| ()),
        "MergeWorker" => {
            super::merge_worker::perform(
                &runtime.database,
                redis,
                integer(args, 0)?,
                integer(args, 1)?,
                optional_string(args, 2)?,
            )
            .await
        }
        "MultiMergeIntoOwnHomeWorker" => {
            super::multi_merge_into_own_home_worker::perform(
                pool,
                redis,
                integer(args, 0)?,
                args.get(1).unwrap_or(&Value::Null),
                args.get(2).unwrap_or(&Value::Null),
            )
            .await
        }
        "MentionResolveWorker" => with_activitypub_storage!(|context, storage| {
            super::mention_resolve_worker::perform(
                &mut context,
                &storage,
                integer(args, 0)?,
                string(args, 1)?,
                optional_string(args, 2)?,
            )
            .await
        }),
        "MuteWorker" => {
            super::mute_worker::perform(
                &runtime.database,
                redis,
                integer(args, 0)?,
                integer(args, 1)?,
            )
            .await
        }
        "MoveWorker" => with_payload_context!(|payload_context| {
            let root_url = runtime.activitypub.renderer.ctx.routes.root_url();
            super::move_worker::perform(
                &mut super::move_worker::Context {
                    pool,
                    redis,
                    rails_root: &runtime.rails_root,
                    default_locale: crate::config::i18n::default_locale(&runtime.env),
                    root_url: Some(&root_url),
                    renderer: &runtime.activitypub.renderer,
                    payload_context: &payload_context,
                },
                integer(args, 0)?,
                integer(args, 1)?,
            )
            .await
        }),
        "PollExpirationNotifyWorker" => {
            super::poll_expiration_notify_worker::perform(
                pool,
                redis,
                integer(args, 0)?,
                Utc::now(),
            )
            .await
        }
        "PostProcessMediaWorker" => {
            let backend = runtime.activitypub.storage_backend()?;
            let mirror = runtime.activitypub.storage_backend()?;
            let storage = runtime.storage(&backend);
            super::post_process_media_worker::perform(
                pool,
                &storage,
                &mirror,
                integer(args, 0)?,
                &runtime.activitypub.binaries,
            )
            .await
        }
        "PublishAnnouncementReactionWorker" => {
            super::publish_announcement_reaction_worker::perform(
                pool,
                redis,
                &runtime.activitypub.renderer,
                integer(args, 0)?,
                string(args, 1)?,
            )
            .await
        }
        "PublishScheduledAnnouncementWorker" => {
            with_verifier_storage!(|context, storage, verifier| {
                super::publish_scheduled_announcement_worker::perform(
                    &verifier,
                    &mut context,
                    &storage,
                    &runtime.activitypub.renderer,
                    integer(args, 0)?,
                )
                .await
            })
        }
        "PublishScheduledStatusWorker" => {
            with_verifier_storage!(|context, storage, verifier| {
                super::publish_scheduled_status_worker::perform(
                    &verifier,
                    &mut context,
                    &storage,
                    integer(args, 0)?,
                    None,
                )
                .await
            })
        }
        "PushUpdateWorker" => {
            super::push_update_worker::perform(
                pool,
                redis,
                &runtime.activitypub.renderer,
                integer(args, 0)?,
                integer(args, 1)?,
                optional_string(args, 2)?,
                update_option(args, 3)?,
            )
            .await
        }
        "PushConversationWorker" => {
            super::push_conversation_worker::perform(
                pool,
                redis,
                &runtime.activitypub.renderer,
                integer(args, 0)?,
                Utc::now(),
            )
            .await
        }
        "PurgeCustomEmojiWorker" => {
            let backend = runtime.activitypub.storage_backend()?;
            super::purge_custom_emoji_worker::perform(
                pool,
                string(args, 0)?,
                &runtime.paperclip,
                &backend,
                &runtime.env,
            )
            .await
        }
        "RegenerationWorker" => {
            super::regeneration_worker::perform(&runtime.database, redis, integer(args, 0)?).await
        }
        "RefollowWorker" => {
            let root_url = runtime.activitypub.renderer.ctx.routes.root_url();
            super::refollow_worker::perform(
                pool,
                redis,
                &runtime.activitypub.config,
                integer(args, 0)?,
                Some(&root_url),
                &runtime.activitypub.renderer.ctx,
            )
            .await
        }
        "RedownloadAvatarWorker" | "RedownloadHeaderWorker" => {
            let date = JobClock::now().date;
            let backend = runtime.activitypub.storage_backend()?;
            let storage = runtime.storage(&backend);
            let media_kind = if kind == "RedownloadAvatarWorker" {
                crate::models::account::MediaKind::Avatar
            } else {
                crate::models::account::MediaKind::Header
            };
            super::redownload_avatar_worker::perform(
                pool,
                &storage,
                integer(args, 0)?,
                media_kind,
                crate::models::concerns::remotable::Fetch {
                    date: &date,
                    environment: &runtime.activitypub.environment,
                    signer: None,
                },
            )
            .await
        }
        "RedownloadMediaWorker" => {
            let date = JobClock::now().date;
            let backend = runtime.activitypub.storage_backend()?;
            let storage = runtime.storage(&backend);
            super::redownload_media_worker::perform(
                pool,
                &storage,
                integer(args, 0)?,
                &date,
                &runtime.activitypub.environment,
                &runtime.activitypub.binaries,
            )
            .await?
            .map_err(|error| AppError::Internal(error.to_string()))
        }
        "RemoteAccountRefreshWorker" => with_activitypub_storage!(|context, storage| {
            super::remote_account_refresh_worker::perform(&mut context, &storage, integer(args, 0)?)
                .await
        }),
        "RemovalWorker" => {
            let JobClock { now, date, created } = JobClock::now();
            let loader = runtime.activitypub.loader(&date);
            let payload_context = crate::app::serializers::ap_hydrate::PayloadContext {
                loader: &loader,
                authorized_fetch_mode: runtime
                    .activitypub
                    .authorized_fetch_mode(pool, redis)
                    .await?,
                created: &created,
            };
            let mut context = crate::app::services::remove_status_service::Context {
                pool,
                redis,
                s3_permissions: &runtime.activitypub.s3_permissions,
                cache_buster_enabled: runtime.activitypub.cache_buster_enabled,
                now,
            };
            let backend = runtime.activitypub.storage_backend()?;
            let storage = runtime.storage(&backend);
            super::removal_worker::perform(
                &mut context,
                &storage,
                &runtime.activitypub.renderer,
                &payload_context,
                integer(args, 0)?,
                &super::removal_worker::options_from(args.get(1)),
            )
            .await
        }
        "RemoveFromPublicStatusesIndexWorker" => {
            super::remove_from_public_statuses_index_worker::perform(
                pool,
                &runtime.elasticsearch,
                integer(args, 0)?,
            )
            .await
            .map_err(|error| AppError::Internal(error.to_string()))
        }
        "RemoveFeaturedTagWorker" => {
            let JobClock { date, created, .. } = JobClock::now();
            let loader = runtime.activitypub.loader(&date);
            let context = crate::app::services::create_featured_tag_service::PayloadContext {
                serializer: &runtime.activitypub.renderer.ctx,
                loader: &loader,
                authorized_fetch_mode: runtime
                    .activitypub
                    .authorized_fetch_mode(pool, redis)
                    .await?,
                created: &created,
            };
            super::remove_featured_tag_worker::perform(
                pool,
                redis,
                integer(args, 0)?,
                integer(args, 1)?,
                &context,
            )
            .await
        }
        "ResolveAccountWorker" => with_activitypub_storage!(|context, storage| {
            super::resolve_account_worker::perform(&mut context, &storage, string(args, 0)?).await
        }),
        "TagUnmergeWorker" => {
            super::tag_unmerge_worker::perform(
                &runtime.database,
                redis,
                integer(args, 0)?,
                integer(args, 1)?,
            )
            .await
        }
        "TaggedCollectionResolveWorker" => {
            with_verifier_storage!(|context, storage, verifier| {
                super::tagged_collection_resolve_worker::perform(
                    &verifier,
                    &mut context,
                    &storage,
                    integer(args, 0)?,
                    string(args, 1)?,
                    option_value(args, 2)
                        .and_then(|value| value.get("request_id"))
                        .and_then(Value::as_str),
                )
                .await
            })
        }
        "ThreadResolveWorker" => with_verifier_storage!(|context, storage, verifier| {
            let options = option_value(args, 2);
            let prefetched = options
                .and_then(|value| value.get("prefetched_body"))
                .map(|value| match value {
                    Value::String(value) => value.clone(),
                    value => serde_json::to_string(value).unwrap_or_default(),
                });
            super::thread_resolve_worker::perform(
                &verifier,
                &mut context,
                &storage,
                integer(args, 0)?,
                string(args, 1)?,
                prefetched.as_deref(),
                options
                    .and_then(|value| value.get("request_id"))
                    .and_then(Value::as_str),
            )
            .await
        }),
        "UnfavouriteWorker" => {
            super::unfavourite_worker::perform(
                pool,
                redis,
                &runtime.activitypub.renderer,
                integer(args, 0)?,
                integer(args, 1)?,
            )
            .await
        }
        "UnfilterNotificationsWorker" => {
            super::unfilter_notifications_worker::perform(
                pool,
                redis,
                integer(args, 0)?,
                integer(args, 1)?,
            )
            .await
        }
        "UnmergeWorker" => {
            super::unmerge_worker::perform(
                &runtime.database,
                redis,
                integer(args, 0)?,
                integer(args, 1)?,
                optional_string(args, 2)?,
            )
            .await
        }
        "UnpublishAnnouncementWorker" => {
            super::unpublish_announcement_worker::perform(pool, redis, integer(args, 0)?).await
        }
        "UnfollowFollowWorker" => {
            super::unfollow_follow_worker::perform(
                pool,
                redis,
                &runtime.activitypub,
                integer(args, 0)?,
                integer(args, 1)?,
                integer(args, 2)?,
                optional_boolean(args, 3)?.unwrap_or(false),
            )
            .await
        }
        "UpdateAccountReachWorker" => {
            crate::models::account_reach_filter::update_account_reach(
                pool,
                redis,
                integer(args, 0)?,
            )
            .await
        }
        "UpdateLinkCardAttributionWorker" => {
            super::update_link_card_attribution_worker::perform(pool, integer(args, 0)?).await
        }
        "TriggerWebhookWorker" => {
            super::trigger_webhook_worker::perform(
                pool,
                redis,
                &runtime.activitypub.renderer,
                string(args, 0)?,
                string(args, 1)?,
                integer(args, 2)?,
                Utc::now(),
            )
            .await
        }
        "VerifyAccountLinksWorker" => {
            let JobClock { now, date, .. } = JobClock::now();
            super::verify_account_links_worker::perform(
                pool,
                &runtime.activitypub.renderer.ctx.uris,
                integer(args, 0)?,
                now.naive_utc(),
                &date,
                &runtime.activitypub.environment,
            )
            .await
        }
        "Webhooks::DeliveryWorker" => {
            super::webhooks::delivery_worker::perform(
                pool,
                &runtime.activitypub.environment,
                integer(args, 0)?,
                string(args, 1)?,
            )
            .await
        }
        "Web::PushNotificationWorker" => {
            let contact_email = runtime
                .activitypub
                .settings
                .read_string(pool, redis, "site_contact_email")
                .await?;
            let config = super::web_push_notification_worker::Config::resolve(
                &runtime.env,
                &runtime.activitypub.environment,
                &runtime.secret_key_base,
                contact_email,
            )?;
            super::web_push_notification_worker::perform(
                pool,
                &runtime.activitypub.renderer,
                &config,
                integer(args, 0)?,
                integer(args, 1)?,
                Utc::now(),
            )
            .await
            .map(|_| ())
            .map_err(|error| AppError::Internal(error.to_string()))
        }
        _ => Err(AppError::Internal(format!(
            "native worker dispatcher does not implement {kind}"
        ))),
    }
}

fn argument(args: &[Value], index: usize) -> AppResult<&Value> {
    args.get(index)
        .ok_or_else(|| AppError::Internal(format!("native worker argument {index} is missing")))
}

fn integer(args: &[Value], index: usize) -> AppResult<i64> {
    argument(args, index)?
        .as_i64()
        .ok_or_else(|| AppError::Internal(format!("native worker argument {index} is not integer")))
}

fn integers(args: &[Value], index: usize) -> AppResult<Vec<i64>> {
    match argument(args, index)? {
        Value::Array(values) => values
            .iter()
            .map(|value| {
                value.as_i64().ok_or_else(|| {
                    AppError::Internal(format!(
                        "native worker argument {index} contains a non-integer"
                    ))
                })
            })
            .collect(),
        _ => integer(args, index).map(|value| vec![value]),
    }
}

fn optional_integer(args: &[Value], index: usize) -> AppResult<Option<i64>> {
    match args.get(index) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value.as_i64().map(Some).ok_or_else(|| {
            AppError::Internal(format!(
                "native worker argument {index} is not optional integer"
            ))
        }),
    }
}

fn optional_i32(args: &[Value], index: usize) -> AppResult<Option<i32>> {
    optional_integer(args, index)?
        .map(|value| {
            i32::try_from(value).map_err(|_| {
                AppError::Internal(format!("native worker argument {index} is outside i32"))
            })
        })
        .transpose()
}

fn string(args: &[Value], index: usize) -> AppResult<&str> {
    argument(args, index)?
        .as_str()
        .ok_or_else(|| AppError::Internal(format!("native worker argument {index} is not string")))
}

fn fasp_lifecycle_category(kind: &str) -> Option<&'static str> {
    match kind {
        "Fasp::AnnounceAccountLifecycleEventWorker" => Some("account"),
        "Fasp::AnnounceContentLifecycleEventWorker" => Some("content"),
        _ => None,
    }
}

fn optional_string(args: &[Value], index: usize) -> AppResult<Option<&str>> {
    match args.get(index) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) => Ok(Some(value)),
        Some(_) => Err(AppError::Internal(format!(
            "native worker argument {index} is not optional string"
        ))),
    }
}

fn optional_boolean(args: &[Value], index: usize) -> AppResult<Option<bool>> {
    match args.get(index) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(value)) => Ok(Some(*value)),
        Some(_) => Err(AppError::Internal(format!(
            "native worker argument {index} is not optional boolean"
        ))),
    }
}

/// The `options = {}` argument of `FeedInsertWorker` and `PushUpdateWorker`: `update?` is the
/// truthiness of `options['update']`. Anything but a Hash fails in `symbolize_keys` upstream.
fn update_option(args: &[Value], index: usize) -> AppResult<bool> {
    match args.get(index) {
        None => Ok(false),
        Some(Value::Object(options)) => Ok(options
            .get("update")
            .is_some_and(|value| !matches!(value, Value::Null | Value::Bool(false)))),
        Some(_) => Err(AppError::Internal(format!(
            "native worker argument {index} is not a Hash"
        ))),
    }
}

fn option_value(args: &[Value], index: usize) -> Option<&serde_json::Map<String, Value>> {
    args.get(index).and_then(Value::as_object)
}

fn parse_naive_datetime(value: &Value) -> Option<chrono::NaiveDateTime> {
    value
        .as_str()
        .and_then(|value| chrono::DateTime::parse_from_rfc3339(value).ok())
        .map(|value| value.naive_utc())
}

fn replies_options(
    value: Option<&Value>,
) -> crate::app::services::activitypub_fetch_replies_service::Options {
    let map = value.and_then(Value::as_object);
    crate::app::services::activitypub_fetch_replies_service::Options {
        max_pages: map
            .and_then(|map| map.get("max_pages"))
            .and_then(Value::as_u64)
            .and_then(|value| usize::try_from(value).ok()),
        allow_synchronous_requests: match map.and_then(|map| map.get("allow_synchronous_requests"))
        {
            None => true,
            Some(value) => !matches!(value, Value::Null | Value::Bool(false)),
        },
        batch_id: map
            .and_then(|map| map.get("batch_id"))
            .and_then(Value::as_str)
            .map(str::to_owned),
        request_id: map
            .and_then(|map| map.get("request_id"))
            .and_then(Value::as_str)
            .map(str::to_owned),
    }
}

fn distribution_options(
    value: Option<&Value>,
) -> crate::app::services::fan_out_on_write_service::Options {
    let map = value.and_then(Value::as_object);
    crate::app::services::fan_out_on_write_service::Options {
        update: map
            .and_then(|map| map.get("update"))
            .is_some_and(|value| !matches!(value, Value::Null | Value::Bool(false))),
        silenced_account_ids: map
            .and_then(|map| map.get("silenced_account_ids"))
            .and_then(Value::as_array)
            .map(|values| values.iter().filter_map(Value::as_i64).collect()),
        skip_notifications: map
            .and_then(|map| map.get("skip_notifications"))
            .is_some_and(|value| !matches!(value, Value::Null | Value::Bool(false))),
    }
}

/// An argument Ruby defaults to `[]`, as `exclude_inboxes = []` in the raw distribution workers:
/// the pins controller and the featured tag services enqueue them without it.
fn optional_strings(args: &[Value], index: usize) -> AppResult<Vec<String>> {
    match args.get(index) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(_) => strings(args, index),
    }
}

fn strings(args: &[Value], index: usize) -> AppResult<Vec<String>> {
    argument(args, index)?
        .as_array()
        .ok_or_else(|| AppError::Internal(format!("native worker argument {index} is not array")))
        .and_then(|values| {
            values
                .iter()
                .map(|value| {
                    value.as_str().map(str::to_owned).ok_or_else(|| {
                        AppError::Internal(format!(
                            "native worker argument {index} contains a non-string"
                        ))
                    })
                })
                .collect()
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn feed_insert_and_push_update_read_update_from_their_options_hash() {
        let args = |options: Option<Value>| {
            let mut args = vec![json!(1), json!(2), json!("home")];
            args.extend(options);
            args
        };
        assert!(
            !update_option(&args(None), 3).unwrap(),
            "options defaults to {{}}"
        );
        assert!(!update_option(&args(Some(json!({}))), 3).unwrap());
        assert!(!update_option(&args(Some(json!({ "update": false }))), 3).unwrap());
        assert!(!update_option(&args(Some(json!({ "update": null }))), 3).unwrap());
        assert!(update_option(&args(Some(json!({ "update": true }))), 3).unwrap());
        assert!(
            update_option(&args(Some(json!({ "update": "yes" }))), 3).unwrap(),
            "any value but nil and false is truthy in Ruby"
        );
        for not_a_hash in [json!(true), json!(null), json!("update")] {
            assert!(
                update_option(&args(Some(not_a_hash.clone())), 3).is_err(),
                "{not_a_hash}"
            );
        }
    }

    #[test]
    fn raw_distribution_takes_exclude_inboxes_as_optional_like_ruby() {
        let two = [json!("{}"), json!(1)];
        assert!(optional_strings(&two, 2).unwrap().is_empty());
        let null = [json!("{}"), json!(1), Value::Null];
        assert!(optional_strings(&null, 2).unwrap().is_empty());
        let given = [json!("{}"), json!(1), json!(["https://example.com/inbox"])];
        assert_eq!(
            optional_strings(&given, 2).unwrap(),
            vec!["https://example.com/inbox".to_owned()]
        );
        assert!(optional_strings(&[json!("{}"), json!(1), json!("inbox")], 2).is_err());
    }

    #[tokio::test]
    async fn shutdown_drains_until_the_deadline_and_exits_before_systemd_kills_it() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("tmp")).unwrap();
        let environment = Env::from([(
            "MASTODON_SIDEKIQ_READY_FILENAME".to_owned(),
            "ready".to_owned(),
        )]);
        let mut ready = ReadyFile::resolve(&environment, root.path()).unwrap();
        ready.touch().unwrap();
        assert!(root.path().join("tmp/ready").is_file());
        ready.remove();
        assert!(!root.path().join("tmp/ready").exists());
        let invalid = Env::from([(
            "MASTODON_SIDEKIQ_READY_FILENAME".to_owned(),
            "../ready".to_owned(),
        )]);
        assert!(ReadyFile::resolve(&invalid, root.path()).is_err());

        let now = Instant::now();
        let deadlines = shutdown_deadlines(now);
        assert_eq!(
            deadlines.drain.duration_since(now),
            StdDuration::from_secs(10)
        );
        assert!(deadlines.exit.duration_since(now) < StdDuration::from_secs(15));
        assert_eq!(
            finish_before(
                Instant::now() + StdDuration::from_secs(1),
                std::future::ready(7)
            )
            .await,
            Some(7)
        );
        assert!(finish_before(Instant::now(), std::future::pending::<()>())
            .await
            .is_none());
    }

    #[test]
    fn every_weighted_fetch_checks_each_configured_queue_once() {
        let order = weighted_queue_order(&mut QueueRng::new());
        assert_eq!(order.len(), QUEUES.len());
        for queue in QUEUES {
            assert!(order.contains(&(queue.name, queue.redis_key)));
        }
    }

    #[test]
    fn delivery_retries_use_the_delivery_schedule() {
        assert_eq!(
            retry_delay("ActivityPub::DeliveryWorker", 0),
            Duration::seconds(15)
        );
        assert_eq!(
            retry_delay("ActivityPub::LowPriorityDeliveryWorker", 0),
            Duration::seconds(15)
        );
        assert!((15_000..25_000).contains(&retry_delay("BlockWorker", 0).num_milliseconds()));
    }

    #[test]
    fn host_validation_failures_are_acknowledged_without_retry() {
        assert!(discard_without_retry(
            "AnyWorker",
            &serde_json::json!([]),
            &AppError::HostValidation("blocked host".to_owned())
        ));
        assert!(!discard_without_retry(
            "AnyWorker",
            &serde_json::json!([]),
            &AppError::InvalidUri
        ));
    }

    #[test]
    fn mail_delivery_deserialization_failures_are_acknowledged_without_retry() {
        let error =
            AppError::Serialization(serde_json::from_str::<serde_json::Value>("{").unwrap_err());
        assert!(discard_without_retry(
            crate::app::workers::mail_delivery_job::NATIVE_KIND,
            &serde_json::json!({}),
            &error
        ));
        let active_job = serde_json::json!([{
            "job_class": "ActionMailer::MailDeliveryJob"
        }]);
        assert!(discard_without_retry(
            "Sidekiq::ActiveJob::Wrapper",
            &active_job,
            &AppError::InvalidParameter("missing GlobalID".to_owned())
        ));
        assert!(!discard_without_retry(
            "AnyWorker",
            &serde_json::json!([]),
            &error
        ));
    }

    #[test]
    fn fasp_lifecycle_workers_use_the_model_category() {
        assert_eq!(
            fasp_lifecycle_category("Fasp::AnnounceAccountLifecycleEventWorker"),
            Some("account")
        );
        assert_eq!(
            fasp_lifecycle_category("Fasp::AnnounceContentLifecycleEventWorker"),
            Some("content")
        );
        assert_eq!(fasp_lifecycle_category("Fasp::AnnounceTrendWorker"), None);
    }
}
