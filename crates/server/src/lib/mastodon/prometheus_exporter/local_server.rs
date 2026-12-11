use std::collections::BTreeMap;
use std::net::{Ipv6Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::extract::DefaultBodyLimit;
use axum::extract::State;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::Router;
use futures_util::StreamExt;
use serde::Serialize;
use socket2::{Domain, Protocol, Socket, Type};
use sqlx::PgPool;
use tokio::io::AsyncWriteExt;
use tokio::sync::{mpsc, oneshot};

use crate::app::jobs::SidekiqStats;
use crate::config::prometheus_exporter::Config;

#[derive(Clone)]
pub struct Runtime {
    detailed: bool,
    sidekiq_detailed: bool,
    client: Client,
}

#[derive(Clone)]
enum Client {
    Disabled,
    Local(Arc<Mutex<Collector>>),
    Remote(mpsc::Sender<RemoteCommand>),
}

enum RemoteCommand {
    Metric(String),
    Flush(oneshot::Sender<()>),
}

#[derive(Serialize)]
struct WebMetric<'a> {
    r#type: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    timings: Option<Timings>,
    #[serde(skip_serializing_if = "Option::is_none")]
    queue_time: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    status: Option<u16>,
    default_labels: &'a BTreeMap<String, String>,
}

#[derive(Serialize)]
struct Timings {
    total_duration: f64,
}

#[derive(Default)]
struct Collector {
    prefix: String,
    requests: BTreeMap<Labels, u64>,
    duration: Summary,
    redis_duration: Summary,
    sql_duration: Summary,
    memcache_duration: Summary,
    queue: Summary,
    sidekiq_duration: Summary,
    sidekiq_initialized: bool,
    gauges: BTreeMap<String, MetricValues>,
    counters: BTreeMap<String, MetricValues>,
    received_metrics: u64,
    sessions: u64,
    bad_metrics: u64,
}

#[derive(Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Labels(BTreeMap<String, String>);

#[derive(Default)]
struct Summary {
    entries: BTreeMap<Labels, SummaryEntry>,
    current_buffer: usize,
    last_rotated: Option<Instant>,
}

struct SummaryEntry {
    samples: [Vec<f64>; 2],
    sum: f64,
    count: u64,
}

#[derive(Default)]
struct MetricValues {
    entries: BTreeMap<Labels, TimedValue>,
}

struct TimedValue {
    value: f64,
    expires_at: Option<Instant>,
}

const PROCESS_GAUGES: [(&str, &str); 11] = [
    ("heap_free_slots", "Free ruby heap slots."),
    ("heap_live_slots", "Used ruby heap slots."),
    ("v8_heap_size", "Total JavaScript V8 heap size (bytes)."),
    (
        "v8_used_heap_size",
        "Total used JavaScript V8 heap size (bytes).",
    ),
    ("v8_physical_size", "Physical size consumed by V8 heaps."),
    ("v8_heap_count", "Number of V8 contexts running."),
    ("rss", "Total RSS used by process."),
    (
        "malloc_increase_bytes_limit",
        "Limit before Ruby triggers a GC against current objects (bytes).",
    ),
    (
        "oldmalloc_increase_bytes_limit",
        "Limit before Ruby triggers a major GC against old objects (bytes).",
    ),
    ("marking_time", "Time spent in GC marking."),
    ("sweeping_time", "Time spent in GC sweeping."),
];

const PROCESS_COUNTERS: [(&str, &str); 3] = [
    ("major_gc_ops_total", "Major GC operations by process."),
    ("minor_gc_ops_total", "Minor GC operations by process."),
    (
        "allocated_objects_total",
        "Total number of allocated objects by process.",
    ),
];

const ACTIVE_RECORD_GAUGES: [(&str, &str); 6] = [
    (
        "active_record_connection_pool_connections",
        "Total connections in pool",
    ),
    (
        "active_record_connection_pool_busy",
        "Connections in use in pool",
    ),
    (
        "active_record_connection_pool_dead",
        "Dead connections in pool",
    ),
    (
        "active_record_connection_pool_idle",
        "Idle connections in pool",
    ),
    (
        "active_record_connection_pool_waiting",
        "Connection requests waiting",
    ),
    (
        "active_record_connection_pool_size",
        "Maximum allowed connection pool size",
    ),
];

const PUMA_GAUGES: [(&str, &str); 8] = [
    ("puma_workers", "Number of puma workers."),
    ("puma_booted_workers", "Number of puma workers booted."),
    ("puma_old_workers", "Number of old puma workers."),
    (
        "puma_running_threads",
        "Number of puma threads currently running.",
    ),
    (
        "puma_request_backlog",
        "Number of requests waiting to be processed by a puma thread.",
    ),
    (
        "puma_thread_pool_capacity",
        "Number of puma threads available at current scale.",
    ),
    (
        "puma_max_threads",
        "Number of puma threads at available at max scale.",
    ),
    (
        "puma_busy_threads",
        "Wholistic stat reflecting the overall current state of work to be done and the capacity to do it",
    ),
];

const SIDEKIQ_PROCESS_GAUGES: [(&str, &str); 2] = [
    ("sidekiq_process_busy", "Number of running jobs"),
    ("sidekiq_process_concurrency", "Maximum concurrency"),
];

const SIDEKIQ_QUEUE_GAUGES: [(&str, &str); 2] = [
    ("sidekiq_queue_backlog", "Size of the sidekiq queue."),
    (
        "sidekiq_queue_latency_seconds",
        "Latency of the sidekiq queue.",
    ),
];

const SIDEKIQ_STATS_GAUGES: [(&str, &str); 8] = [
    ("sidekiq_stats_dead_size", "Size of dead the queue"),
    ("sidekiq_stats_enqueued", "Number of enqueued jobs"),
    ("sidekiq_stats_failed", "Number of failed jobs"),
    ("sidekiq_stats_processed", "Total number of processed jobs"),
    ("sidekiq_stats_processes_size", "Number of processes"),
    ("sidekiq_stats_retry_size", "Size of the retries queue"),
    (
        "sidekiq_stats_scheduled_size",
        "Size of the scheduled queue",
    ),
    (
        "sidekiq_stats_workers_size",
        "Number of jobs actively being processed",
    ),
];

const SIDEKIQ_COUNTERS: [(&str, &str); 4] = [
    (
        "sidekiq_jobs_total",
        "Total number of sidekiq jobs executed.",
    ),
    (
        "sidekiq_restarted_jobs_total",
        "Total number of sidekiq jobs that we restarted because of a sidekiq shutdown.",
    ),
    (
        "sidekiq_failed_jobs_total",
        "Total number of failed sidekiq jobs.",
    ),
    (
        "sidekiq_dead_jobs_total",
        "Total number of dead sidekiq jobs.",
    ),
];

const MAX_METRIC_BYTES: usize = 1024 * 1024;

impl Runtime {
    pub fn resolve(config: Config) -> Self {
        if !config.enabled {
            return Self {
                detailed: config.detailed,
                sidekiq_detailed: config.sidekiq_detailed,
                client: Client::Disabled,
            };
        }
        let client = if config.local {
            // Deviation: `mastodon server` runs web and worker in one process, which shares one
            // local exporter rather than binding its port twice.
            static LOCAL: std::sync::OnceLock<Arc<Mutex<Collector>>> = std::sync::OnceLock::new();
            let collector = LOCAL.get_or_init(|| {
                let collector = Arc::new(Mutex::new(Collector::default()));
                start_local_server(config.local_host, config.local_port, collector.clone());
                collector
            });
            Client::Local(collector.clone())
        } else {
            Client::Remote(start_remote_client(config.remote_host, config.remote_port))
        };
        Self {
            detailed: config.detailed,
            sidekiq_detailed: config.sidekiq_detailed,
            client,
        }
    }

    pub fn enabled(&self) -> bool {
        !matches!(self.client, Client::Disabled)
    }

    pub fn detailed(&self) -> bool {
        self.detailed
    }

    pub fn sidekiq_detailed(&self) -> bool {
        self.sidekiq_detailed
    }

    fn emit(&self, value: serde_json::Value) {
        match &self.client {
            Client::Disabled => {}
            Client::Local(collector) => collector
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .collect(&value),
            Client::Remote(sender) => {
                let _ = sender.try_send(RemoteCommand::Metric(value.to_string()));
            }
        }
    }

    pub fn emit_process(&self, process_type: &str) {
        self.emit(serde_json::json!({
            "type": "process",
            "metric_labels": { "type": process_type },
            "hostname": hostname(),
            "pid": std::process::id(),
            "rss": resident_bytes(),
        }));
    }

    pub fn emit_active_record(&self, process_type: &str, pools: &[(&str, PgPool)]) {
        let hostname = hostname();
        for (pool_name, pool) in pools {
            let connections = pool.size();
            let idle = u32::try_from(pool.num_idle()).unwrap_or(u32::MAX);
            let options = pool.connect_options();
            self.emit(serde_json::json!({
                "type": "active_record",
                "metric_labels": {
                    "type": process_type,
                    "pool_name": pool_name,
                    "dbconfig_database": options.get_database().unwrap_or_default(),
                    "dbconfig_host": options.get_host(),
                },
                "hostname": hostname,
                "pid": std::process::id(),
                "connections": connections,
                "busy": connections.saturating_sub(idle),
                "idle": idle,
                "size": pool.options().get_max_connections(),
            }));
        }
    }

    pub fn start_process_metrics(
        &self,
        process_type: &'static str,
        pools: Vec<(&'static str, PgPool)>,
    ) {
        if !self.enabled() {
            return;
        }
        let runtime = self.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(30));
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                interval.tick().await;
                runtime.emit_process(process_type);
                runtime.emit_active_record(process_type, &pools);
            }
        });
    }

    pub fn emit_sidekiq_process(
        &self,
        busy: usize,
        concurrency: usize,
        queues: &str,
        identity: &str,
        tag: &str,
        quiet: bool,
    ) {
        self.emit(serde_json::json!({
            "type": "sidekiq_process",
            "process": {
                "busy": busy,
                "concurrency": concurrency,
                "labels": {
                    "labels": "",
                    "hostname": hostname(),
                    "queues": queues,
                    "quiet": quiet,
                    "tag": tag,
                    "identity": identity,
                },
            },
        }));
    }

    pub fn emit_sidekiq_queues(&self, queues: &[(&str, u64, f64)]) {
        if !self.sidekiq_detailed {
            return;
        }
        let queues = queues
            .iter()
            .map(|(queue, backlog, latency_seconds)| {
                serde_json::json!({
                    "backlog": backlog,
                    "latency_seconds": latency_seconds.trunc(),
                    "labels": { "queue": queue },
                })
            })
            .collect::<Vec<_>>();
        self.emit(serde_json::json!({ "type": "sidekiq_queue", "queues": queues }));
    }

    pub fn emit_sidekiq_stats(&self, stats: &SidekiqStats) {
        if !self.sidekiq_detailed {
            return;
        }
        self.emit(serde_json::json!({
            "type": "sidekiq_stats",
            "stats": {
                "dead_size": stats.dead_size,
                "enqueued": stats.enqueued,
                "failed": stats.failed,
                "processed": stats.processed,
                "processes_size": stats.processes_size,
                "retry_size": stats.retry_size,
                "scheduled_size": stats.scheduled_size,
                "workers_size": stats.workers_size,
            },
        }));
    }

    pub fn record_sidekiq(
        &self,
        name: &str,
        queue: &str,
        success: bool,
        shutdown: bool,
        duration: Duration,
    ) {
        if !self.sidekiq_detailed {
            return;
        }
        self.emit(serde_json::json!({
            "type": "sidekiq",
            "name": name,
            "queue": queue,
            "success": success,
            "shutdown": shutdown,
            "duration": duration.as_secs_f64(),
        }));
    }

    pub fn record_sidekiq_dead(&self, name: &str) {
        if self.sidekiq_detailed {
            self.emit(serde_json::json!({
                "type": "sidekiq",
                "name": name,
                "dead": true,
            }));
        }
    }

    pub async fn flush(&self, timeout: Duration) {
        let Client::Remote(sender) = &self.client else {
            return;
        };
        let (done, receiver) = oneshot::channel();
        let flush = async {
            sender.send(RemoteCommand::Flush(done)).await.ok()?;
            receiver.await.ok()
        };
        let _ = tokio::time::timeout(timeout, flush).await;
    }

    pub fn record(
        &self,
        queue_time: Option<f64>,
        status: u16,
        elapsed: Duration,
        labels: BTreeMap<String, String>,
    ) {
        match &self.client {
            Client::Disabled => {}
            Client::Local(collector) => {
                collector
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .observe(queue_time, status, elapsed, labels, self.detailed);
            }
            Client::Remote(sender) => {
                let metric = if self.detailed {
                    WebMetric {
                        r#type: "web",
                        timings: Some(Timings {
                            total_duration: elapsed.as_secs_f64(),
                        }),
                        queue_time,
                        status: Some(status),
                        default_labels: &labels,
                    }
                } else {
                    WebMetric {
                        r#type: "web",
                        timings: None,
                        queue_time,
                        status: None,
                        default_labels: &labels,
                    }
                };
                if let Ok(payload) = serde_json::to_string(&metric) {
                    let _ = sender.try_send(RemoteCommand::Metric(payload));
                }
            }
        }
    }
}

impl Collector {
    fn new(prefix: impl Into<String>) -> Self {
        Self {
            prefix: prefix.into(),
            ..Self::default()
        }
    }

    fn observe(
        &mut self,
        queue_time: Option<f64>,
        status: u16,
        elapsed: Duration,
        mut labels: BTreeMap<String, String>,
        detailed: bool,
    ) {
        if detailed {
            let summary_labels = Labels(labels.clone());
            self.duration.observe(summary_labels, elapsed.as_secs_f64());
            labels.insert("status".to_owned(), status.to_string());
        } else {
            labels.insert("status".to_owned(), String::new());
        }
        *self.requests.entry(Labels(labels.clone())).or_default() += 1;
        if let Some(queue_time) = queue_time {
            if detailed {
                labels.remove("status");
            } else {
                labels.clear();
            }
            self.queue.observe(Labels(labels), queue_time);
        }
    }

    fn set_gauge(&mut self, name: &str, labels: &BTreeMap<String, String>, value: f64, ttl: u64) {
        self.gauges.entry(name.to_owned()).or_default().set(
            Labels(labels.clone()),
            value,
            Some(Duration::from_secs(ttl)),
        );
    }

    fn set_counter(&mut self, name: &str, labels: &BTreeMap<String, String>, value: f64, ttl: u64) {
        self.counters.entry(name.to_owned()).or_default().set(
            Labels(labels.clone()),
            value,
            Some(Duration::from_secs(ttl)),
        );
    }

    fn add_counter(&mut self, name: &str, labels: &BTreeMap<String, String>, value: f64) {
        self.counters
            .entry(name.to_owned())
            .or_default()
            .add(Labels(labels.clone()), value);
    }

    fn receive(&mut self, value: &serde_json::Value) {
        self.received_metrics += 1;
        self.collect(value);
    }

    fn collect(&mut self, value: &serde_json::Value) {
        match value
            .get("type")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
        {
            "web" => self.receive_web(value),
            "process" => self.receive_process(value),
            "active_record" => self.receive_active_record(value),
            "puma" => self.receive_puma(value),
            "sidekiq" => self.receive_sidekiq(value),
            "sidekiq_process" => self.receive_sidekiq_process(value),
            "sidekiq_queue" => self.receive_sidekiq_queue(value),
            "sidekiq_stats" => self.receive_sidekiq_stats(value),
            _ => {}
        }
    }

    fn receive_web(&mut self, value: &serde_json::Value) {
        let mut labels = json_labels(value.get("default_labels"));
        labels.extend(json_labels(value.get("custom_labels")));
        let mut request_labels = labels.clone();
        request_labels.insert(
            "status".to_owned(),
            json_label(value.get("status")).unwrap_or_default(),
        );
        *self.requests.entry(Labels(request_labels)).or_default() += 1;
        if let Some(duration) = value
            .pointer("/timings/total_duration")
            .and_then(json_number)
        {
            self.duration.observe(Labels(labels.clone()), duration);
        }
        if let Some(duration) = value
            .pointer("/timings/redis/duration")
            .and_then(json_number)
        {
            self.redis_duration
                .observe(Labels(labels.clone()), duration);
        }
        if let Some(duration) = value.pointer("/timings/sql/duration").and_then(json_number) {
            self.sql_duration.observe(Labels(labels.clone()), duration);
        }
        if let Some(queue_time) = value.get("queue_time").and_then(json_number) {
            self.queue.observe(Labels(labels.clone()), queue_time);
        }
        if let Some(duration) = value
            .pointer("/timings/memcache/duration")
            .and_then(json_number)
        {
            self.memcache_duration.observe(Labels(labels), duration);
        }
    }

    fn receive_process(&mut self, value: &serde_json::Value) {
        let mut labels = json_labels(value.get("metric_labels"));
        insert_json_label(&mut labels, "pid", value.get("pid"));
        insert_json_label(&mut labels, "hostname", value.get("hostname"));
        labels.extend(json_labels(value.get("custom_labels")));
        for (name, _) in PROCESS_GAUGES {
            if let Some(metric) = value.get(name).and_then(json_number) {
                self.set_gauge(name, &labels, metric, 60);
            }
        }
        for (name, _) in PROCESS_COUNTERS {
            if let Some(metric) = value.get(name).and_then(json_number) {
                self.set_counter(name, &labels, metric, 60);
            }
        }
    }

    fn receive_active_record(&mut self, value: &serde_json::Value) {
        let mut labels = json_labels(value.get("metric_labels"));
        insert_json_label(&mut labels, "pid", value.get("pid"));
        insert_json_label(&mut labels, "hostname", value.get("hostname"));
        labels.extend(json_labels(value.get("custom_labels")));
        for (name, _) in ACTIVE_RECORD_GAUGES {
            let source = name
                .strip_prefix("active_record_connection_pool_")
                .unwrap_or(name);
            if let Some(metric) = value.get(source).and_then(json_number) {
                self.set_gauge(name, &labels, metric, 60);
            }
        }
    }

    fn receive_puma(&mut self, value: &serde_json::Value) {
        let mut labels = BTreeMap::new();
        insert_json_label(&mut labels, "phase", value.get("phase"));
        labels.extend(json_labels(value.get("custom_labels")));
        labels.extend(json_labels(value.get("metric_labels")));
        for (name, _) in PUMA_GAUGES {
            let source = name.strip_prefix("puma_").unwrap_or(name);
            if let Some(metric) = value.get(source).and_then(json_number) {
                self.set_gauge(name, &labels, metric, 30);
            }
        }
    }

    fn receive_sidekiq(&mut self, value: &serde_json::Value) {
        self.sidekiq_initialized = true;
        let mut labels = BTreeMap::from([
            (
                "job_name".to_owned(),
                json_label(value.get("name")).unwrap_or_default(),
            ),
            (
                "queue".to_owned(),
                json_label(value.get("queue")).unwrap_or_default(),
            ),
        ]);
        labels.extend(json_labels(value.get("custom_labels")));
        if value.get("dead").and_then(serde_json::Value::as_bool) == Some(true) {
            self.add_counter("sidekiq_dead_jobs_total", &labels, 1.0);
            return;
        }
        if let Some(duration) = value.get("duration").and_then(json_number) {
            self.sidekiq_duration
                .observe(Labels(labels.clone()), duration);
        }
        self.add_counter("sidekiq_jobs_total", &labels, 1.0);
        let shutdown = value.get("shutdown").and_then(serde_json::Value::as_bool) == Some(true);
        if shutdown {
            self.add_counter("sidekiq_restarted_jobs_total", &labels, 1.0);
        } else if value.get("success").and_then(serde_json::Value::as_bool) != Some(true) {
            self.add_counter("sidekiq_failed_jobs_total", &labels, 1.0);
        }
    }

    fn receive_sidekiq_process(&mut self, value: &serde_json::Value) {
        let Some(process) = value.get("process") else {
            return;
        };
        let labels = json_labels(process.get("labels"));
        for (name, _) in SIDEKIQ_PROCESS_GAUGES {
            let source = name.strip_prefix("sidekiq_process_").unwrap_or(name);
            if let Some(metric) = process.get(source).and_then(json_number) {
                self.set_gauge(name, &labels, metric, 60);
            }
        }
    }

    fn receive_sidekiq_queue(&mut self, value: &serde_json::Value) {
        let custom = json_labels(value.get("custom_labels"));
        for queue in value
            .get("queues")
            .and_then(serde_json::Value::as_array)
            .into_iter()
            .flatten()
        {
            let mut labels = json_labels(queue.get("labels"));
            labels.extend(custom.clone());
            for (name, _) in SIDEKIQ_QUEUE_GAUGES {
                let source = name.strip_prefix("sidekiq_queue_").unwrap_or(name);
                if let Some(metric) = queue.get(source).and_then(json_number) {
                    self.set_gauge(name, &labels, metric, 60);
                }
            }
        }
    }

    fn receive_sidekiq_stats(&mut self, value: &serde_json::Value) {
        let Some(stats) = value.get("stats") else {
            return;
        };
        let labels = BTreeMap::new();
        for (name, _) in SIDEKIQ_STATS_GAUGES {
            let source = name.strip_prefix("sidekiq_stats_").unwrap_or(name);
            if let Some(metric) = stats.get(source).and_then(json_number) {
                self.set_gauge(name, &labels, metric, 60);
            }
        }
    }

    fn text(&mut self) -> String {
        let mut metrics = String::new();
        if !self.requests.is_empty() {
            metric_header(
                &mut metrics,
                &self.prefix,
                "http_requests_total",
                "Total HTTP requests from web app.",
                "counter",
            );
            for (labels, value) in &self.requests {
                metrics.push_str(&self.prefix);
                metrics.push_str("http_requests_total");
                labels_text(&mut metrics, &labels.0);
                metrics.push(' ');
                metrics.push_str(&value.to_string());
                metrics.push('\n');
            }
            self.duration.write(
                &mut metrics,
                &self.prefix,
                "http_request_duration_seconds",
                "Time spent in HTTP reqs in seconds.",
            );
            self.redis_duration.write(
                &mut metrics,
                &self.prefix,
                "http_request_redis_duration_seconds",
                "Time spent in HTTP reqs in Redis, in seconds.",
            );
            self.sql_duration.write(
                &mut metrics,
                &self.prefix,
                "http_request_sql_duration_seconds",
                "Time spent in HTTP reqs in SQL in seconds.",
            );
            self.memcache_duration.write(
                &mut metrics,
                &self.prefix,
                "http_request_memcache_duration_seconds",
                "Time spent in HTTP reqs in Memcache in seconds.",
            );
            self.queue.write(
                &mut metrics,
                &self.prefix,
                "http_request_queue_duration_seconds",
                "Time spent queueing the request in load balancer in seconds.",
            );
        }
        if self.sidekiq_initialized {
            self.sidekiq_duration.write(
                &mut metrics,
                &self.prefix,
                "sidekiq_job_duration_seconds",
                "Total time spent in sidekiq jobs.",
            );
            for (name, help) in SIDEKIQ_COUNTERS {
                metric_header(&mut metrics, &self.prefix, name, help, "counter");
                if let Some(values) = self.counters.get(name) {
                    for (labels, entry) in &values.entries {
                        metrics.push_str(&self.prefix);
                        metrics.push_str(name);
                        labels_text(&mut metrics, &labels.0);
                        metrics.push(' ');
                        metrics.push_str(&sample_number(entry.value));
                        metrics.push('\n');
                    }
                }
            }
        }
        for (name, help) in PROCESS_GAUGES
            .into_iter()
            .chain(ACTIVE_RECORD_GAUGES)
            .chain(PUMA_GAUGES)
            .chain(SIDEKIQ_PROCESS_GAUGES)
            .chain(SIDEKIQ_QUEUE_GAUGES)
            .chain(SIDEKIQ_STATS_GAUGES)
        {
            if let Some(values) = self.gauges.get_mut(name) {
                values.write(&mut metrics, &self.prefix, name, help, "gauge");
            }
        }
        for (name, help) in PROCESS_COUNTERS {
            if let Some(values) = self.counters.get_mut(name) {
                values.write(&mut metrics, &self.prefix, name, help, "counter");
            }
        }
        let mut text = String::new();
        gauge(
            &mut text,
            &self.prefix,
            "collector_working",
            "Is the master process collector able to collect metrics",
            u64::from(!metrics.is_empty()),
        );
        gauge(
            &mut text,
            &self.prefix,
            "collector_rss",
            "total memory used by collector process",
            resident_bytes(),
        );
        counter(
            &mut text,
            &self.prefix,
            "collector_metrics_total",
            "Total metrics processed by exporter web.",
            self.received_metrics,
        );
        counter(
            &mut text,
            &self.prefix,
            "collector_sessions_total",
            "Total send_metric sessions processed by exporter web.",
            self.sessions,
        );
        counter(
            &mut text,
            &self.prefix,
            "collector_bad_metrics_total",
            "Total mis-handled metrics by collector.",
            self.bad_metrics,
        );
        text.push_str(&metrics);
        text
    }
}

impl Summary {
    fn observe(&mut self, labels: Labels, value: f64) {
        self.rotate_if_needed();
        let entry = self.entries.entry(labels).or_insert_with(|| SummaryEntry {
            samples: [Vec::new(), Vec::new()],
            sum: 0.0,
            count: 0,
        });
        entry.samples[0].push(value);
        entry.samples[1].push(value);
        entry.sum += value;
        entry.count += 1;
    }

    fn write(&mut self, text: &mut String, prefix: &str, name: &str, help: &str) {
        self.rotate_if_needed();
        metric_header(text, prefix, name, help, "summary");
        for (labels, entry) in &self.entries {
            let mut samples = entry.samples[self.current_buffer].clone();
            samples.sort_by(f64::total_cmp);
            for quantile in [0.99, 0.9, 0.5, 0.1, 0.01] {
                if samples.is_empty() {
                    break;
                }
                let index = ((samples.len() as f64 * quantile).ceil() as usize)
                    .saturating_sub(1)
                    .min(samples.len() - 1);
                let mut with_quantile = labels.0.clone();
                with_quantile.insert("quantile".to_owned(), number(quantile));
                text.push_str(prefix);
                text.push_str(name);
                labels_text(text, &with_quantile);
                text.push(' ');
                text.push_str(&number(samples[index]));
                text.push('\n');
            }
            text.push_str(prefix);
            text.push_str(name);
            text.push_str("_sum");
            labels_text(text, &labels.0);
            text.push(' ');
            text.push_str(&number(entry.sum));
            text.push('\n');
            text.push_str(prefix);
            text.push_str(name);
            text.push_str("_count");
            labels_text(text, &labels.0);
            text.push(' ');
            text.push_str(&entry.count.to_string());
            text.push('\n');
        }
    }

    fn rotate_if_needed(&mut self) {
        let now = Instant::now();
        let last_rotated = self.last_rotated.get_or_insert(now);
        if now.duration_since(*last_rotated) <= Duration::from_secs(120) {
            return;
        }
        *last_rotated = now;
        for entry in self.entries.values_mut() {
            entry.samples[self.current_buffer].clear();
        }
        self.current_buffer = usize::from(self.current_buffer == 0);
    }
}

impl MetricValues {
    fn set(&mut self, labels: Labels, value: f64, ttl: Option<Duration>) {
        self.entries.insert(
            labels,
            TimedValue {
                value,
                expires_at: ttl.map(|ttl| Instant::now() + ttl),
            },
        );
    }

    fn add(&mut self, labels: Labels, value: f64) {
        self.entries
            .entry(labels)
            .and_modify(|entry| entry.value += value)
            .or_insert(TimedValue {
                value,
                expires_at: None,
            });
    }

    fn write(&mut self, text: &mut String, prefix: &str, name: &str, help: &str, kind: &str) {
        let now = Instant::now();
        self.entries
            .retain(|_, entry| entry.expires_at.is_none_or(|expires_at| expires_at >= now));
        if self.entries.is_empty() {
            return;
        }
        metric_header(text, prefix, name, help, kind);
        for (labels, entry) in &self.entries {
            text.push_str(prefix);
            text.push_str(name);
            labels_text(text, &labels.0);
            text.push(' ');
            text.push_str(&sample_number(entry.value));
            text.push('\n');
        }
    }
}

fn start_local_server(host: String, port: u16, collector: Arc<Mutex<Collector>>) {
    tokio::spawn(async move {
        if let Err(error) = serve_collector(&host, port, collector).await {
            tracing::error!(%error, "prometheus collector stopped");
        }
    });
}

async fn serve_collector(
    host: &str,
    port: u16,
    collector: Arc<Mutex<Collector>>,
) -> std::io::Result<()> {
    let listener = bind_listener(host, port).await?;
    axum::serve(listener, local_router(collector)).await
}

async fn bind_listener(host: &str, port: u16) -> std::io::Result<tokio::net::TcpListener> {
    if matches!(host, "ALL" | "ANY") {
        let socket = Socket::new(Domain::IPV6, Type::STREAM, Some(Protocol::TCP))?;
        socket.set_only_v6(false)?;
        socket.set_reuse_address(true)?;
        socket.bind(&SocketAddr::new(Ipv6Addr::UNSPECIFIED.into(), port).into())?;
        socket.listen(1024)?;
        let listener: std::net::TcpListener = socket.into();
        listener.set_nonblocking(true)?;
        tokio::net::TcpListener::from_std(listener)
    } else {
        tokio::net::TcpListener::bind((host, port)).await
    }
}

pub async fn serve(host: &str, port: u16, prefix: &str) -> std::io::Result<()> {
    serve_collector(host, port, Arc::new(Mutex::new(Collector::new(prefix)))).await
}

fn local_router(collector: Arc<Mutex<Collector>>) -> Router {
    Router::new()
        .route("/metrics", get(metrics))
        .route("/ping", get(|| async { "PONG" }))
        .route(
            "/send-metrics",
            post(receive).layer(DefaultBodyLimit::disable()),
        )
        .fallback(|| async {
            (
                StatusCode::NOT_FOUND,
                "Not Found! The Prometheus Ruby Exporter only listens on /ping, /metrics and /send-metrics",
            )
        })
        .with_state(collector)
}

async fn metrics(State(collector): State<Arc<Mutex<Collector>>>, headers: HeaderMap) -> Response {
    let accepts_gzip = headers
        .get(header::ACCEPT_ENCODING)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.contains("gzip"));
    let (text, compressed) = crate::app::lib::request::detached(move || {
        let text = collector
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .text();
        let compressed = accepts_gzip
            .then(|| {
                let mut encoder =
                    flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
                std::io::Write::write_all(&mut encoder, text.as_bytes())
                    .and_then(|()| encoder.finish())
                    .ok()
            })
            .flatten();
        (text, compressed)
    })
    .await;
    let has_compression = compressed.is_some();
    let mut response = compressed.map_or_else(|| text.into_response(), IntoResponse::into_response);
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    if has_compression {
        response.headers_mut().insert(
            header::CONTENT_ENCODING,
            header::HeaderValue::from_static("gzip"),
        );
    }
    response
}

async fn receive(State(collector): State<Arc<Mutex<Collector>>>, body: Body) -> impl IntoResponse {
    collector
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .sessions += 1;
    let mut body = body.into_data_stream();
    let mut buffer = Vec::new();
    while let Some(chunk) = body.next().await {
        let Ok(chunk) = chunk else {
            return bad_metrics(&collector);
        };
        buffer.extend_from_slice(&chunk);
        if receive_buffer(&collector, &mut buffer, false).is_err()
            || buffer.len() > MAX_METRIC_BYTES
        {
            return bad_metrics(&collector);
        }
    }
    if receive_buffer(&collector, &mut buffer, true).is_err() {
        return bad_metrics(&collector);
    }
    (StatusCode::OK, "OK")
}

fn receive_buffer(
    collector: &Arc<Mutex<Collector>>,
    buffer: &mut Vec<u8>,
    finished: bool,
) -> Result<(), serde_json::Error> {
    let mut consumed = 0;
    let mut error = None;
    {
        let mut stream = serde_json::Deserializer::from_slice(buffer).into_iter();
        while let Some(value) = stream.next() {
            match value {
                Ok(value) => {
                    consumed = stream.byte_offset();
                    receive_value(collector, &value);
                }
                Err(failure) if !finished && failure.is_eof() => break,
                Err(failure) => {
                    error = Some(failure);
                    break;
                }
            }
        }
    }
    if consumed > 0 {
        buffer.drain(..consumed);
    }
    error.map_or(Ok(()), Err)
}

fn bad_metrics(collector: &Arc<Mutex<Collector>>) -> (StatusCode, &'static str) {
    collector
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .bad_metrics += 1;
    (StatusCode::INTERNAL_SERVER_ERROR, "Bad Metrics")
}

fn receive_value(collector: &Arc<Mutex<Collector>>, value: &serde_json::Value) {
    collector
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .receive(value);
}

fn json_number(value: &serde_json::Value) -> Option<f64> {
    value.as_f64()
}

fn json_label(value: Option<&serde_json::Value>) -> Option<String> {
    value.map(|value| match value {
        serde_json::Value::String(value) => value.clone(),
        serde_json::Value::Null => String::new(),
        other => other.to_string(),
    })
}

fn insert_json_label(
    labels: &mut BTreeMap<String, String>,
    name: &str,
    value: Option<&serde_json::Value>,
) {
    if let Some(value) = json_label(value) {
        labels.insert(name.to_owned(), value);
    }
}

fn json_labels(value: Option<&serde_json::Value>) -> BTreeMap<String, String> {
    value
        .and_then(serde_json::Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(name, value)| json_label(Some(value)).map(|value| (name.clone(), value)))
        .collect()
}

fn start_remote_client(host: String, port: u16) -> mpsc::Sender<RemoteCommand> {
    let (sender, mut receiver) = mpsc::channel::<RemoteCommand>(10_000);
    tokio::spawn(async move {
        let mut socket = None;
        loop {
            let expires_at = socket.as_ref().map(|(_, opened)| {
                tokio::time::Instant::from_std(*opened + Duration::from_secs(25))
            });
            tokio::select! {
                command = receiver.recv() => match command {
                    Some(RemoteCommand::Metric(payload)) => {
                        if let Err(error) = send_remote(&host, port, &payload, &mut socket).await {
                            socket = None;
                            tracing::warn!(%error, "prometheus exporter dropped a metric");
                        }
                    }
                    Some(RemoteCommand::Flush(done)) => {
                        if let Err(error) = close_remote(&mut socket).await {
                            tracing::warn!(%error, "prometheus exporter flush failed");
                        }
                        let _ = done.send(());
                    }
                    None => break,
                },
                _ = wait_until(expires_at) => {
                    if let Err(error) = close_remote(&mut socket).await {
                        tracing::warn!(%error, "prometheus exporter connection close failed");
                    }
                }
            }
        }
        let _ = close_remote(&mut socket).await;
    });
    sender
}

async fn wait_until(deadline: Option<tokio::time::Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}

async fn send_remote(
    host: &str,
    port: u16,
    payload: &str,
    socket: &mut Option<(tokio::net::TcpStream, Instant)>,
) -> std::io::Result<()> {
    if socket
        .as_ref()
        .is_some_and(|(_, opened)| opened.elapsed() >= Duration::from_secs(25))
    {
        close_remote(socket).await?;
    }
    if socket.is_none() {
        let mut stream = tokio::net::TcpStream::connect((host, port)).await?;
        stream
            .write_all(
                format!(
                    "POST /send-metrics HTTP/1.1\r\nTransfer-Encoding: chunked\r\nHost: {host}\r\nConnection: close\r\nContent-Type: application/octet-stream\r\n\r\n"
                )
                .as_bytes(),
            )
            .await?;
        *socket = Some((stream, Instant::now()));
    }
    let stream = &mut socket.as_mut().expect("prometheus socket exists").0;
    stream
        .write_all(format!("{:X}\r\n", payload.len()).as_bytes())
        .await?;
    stream.write_all(payload.as_bytes()).await?;
    stream.write_all(b"\r\n").await?;
    Ok(())
}

async fn close_remote(
    socket: &mut Option<(tokio::net::TcpStream, Instant)>,
) -> std::io::Result<()> {
    let Some((mut stream, _)) = socket.take() else {
        return Ok(());
    };
    let result = stream.write_all(b"0\r\n\r\n").await;
    let _ = stream.shutdown().await;
    result
}

fn metric_header(text: &mut String, prefix: &str, name: &str, help: &str, kind: &str) {
    text.push_str("# HELP ");
    text.push_str(prefix);
    text.push_str(name);
    text.push(' ');
    text.push_str(help);
    text.push('\n');
    text.push_str("# TYPE ");
    text.push_str(prefix);
    text.push_str(name);
    text.push(' ');
    text.push_str(kind);
    text.push('\n');
}

fn gauge(text: &mut String, prefix: &str, name: &str, help: &str, value: u64) {
    metric_header(text, prefix, name, help, "gauge");
    text.push_str(prefix);
    text.push_str(name);
    text.push(' ');
    text.push_str(&value.to_string());
    text.push('\n');
}

fn counter(text: &mut String, prefix: &str, name: &str, help: &str, value: u64) {
    metric_header(text, prefix, name, help, "counter");
    text.push_str(prefix);
    text.push_str(name);
    text.push(' ');
    text.push_str(&value.to_string());
    text.push('\n');
}

fn labels_text(text: &mut String, labels: &BTreeMap<String, String>) {
    if labels.is_empty() {
        return;
    }
    text.push('{');
    for (index, (key, value)) in labels.iter().enumerate() {
        if index > 0 {
            text.push(',');
        }
        text.push_str(key);
        text.push_str("=\"");
        for character in value.chars() {
            match character {
                '\n' => text.push_str("\\n"),
                '"' => text.push_str("\\\""),
                '\\' => text.push_str("\\\\"),
                character => text.push(character),
            }
        }
        text.push('"');
    }
    text.push('}');
}

fn number(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{value:.1}")
    } else {
        value.to_string()
    }
}

fn sample_number(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{value:.0}")
    } else {
        value.to_string()
    }
}

pub fn hostname() -> String {
    static HOSTNAME: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    HOSTNAME
        .get_or_init(|| {
            std::fs::read_to_string("/etc/hostname")
                .ok()
                .and_then(|value| {
                    value
                        .lines()
                        .map(str::trim)
                        .find(|value| !value.is_empty())
                        .map(str::to_owned)
                })
                .or_else(|| {
                    std::env::var("HOSTNAME")
                        .ok()
                        .filter(|value| !value.is_empty())
                })
                .unwrap_or_default()
        })
        .clone()
}

pub fn resident_bytes() -> u64 {
    let Ok(statm) = std::fs::read_to_string(format!("/proc/{}/statm", std::process::id())) else {
        return 0;
    };
    let Some(pages) = statm
        .split_whitespace()
        .nth(1)
        .and_then(|value| value.parse::<u64>().ok())
    else {
        return 0;
    };
    #[cfg(unix)]
    let page_size = u64::try_from(unsafe { libc::sysconf(libc::_SC_PAGESIZE) }).unwrap_or(4096);
    #[cfg(not(unix))]
    let page_size = 4096;
    pages.saturating_mul(page_size)
}

#[cfg(test)]
mod tests {
    use std::convert::Infallible;

    use axum::body::{to_bytes, Body, Bytes};
    use axum::http::Request;
    use futures_util::stream;
    use tokio::io::AsyncReadExt;
    use tower::ServiceExt;

    use super::*;

    #[tokio::test]
    async fn web_collector_and_server_match_the_ruby_exporter_protocol() {
        let mut collector = Collector::default();
        collector.observe(
            Some(0.25),
            200,
            Duration::from_secs_f64(0.75),
            BTreeMap::new(),
            false,
        );
        collector.observe(
            Some(0.5),
            201,
            Duration::from_secs_f64(1.25),
            BTreeMap::from([
                ("action".to_owned(), "create".to_owned()),
                ("controller".to_owned(), "api/v1/statuses".to_owned()),
            ]),
            true,
        );
        let text = collector.text();
        for expected in [
            "http_requests_total{status=\"\"} 1",
            "http_requests_total{action=\"create\",controller=\"api/v1/statuses\",status=\"201\"} 1",
            "http_request_duration_seconds{action=\"create\",controller=\"api/v1/statuses\",quantile=\"0.99\"} 1.25",
            "http_request_duration_seconds_sum{action=\"create\",controller=\"api/v1/statuses\"} 1.25",
            "http_request_queue_duration_seconds{quantile=\"0.99\"} 0.25",
            "http_request_queue_duration_seconds{action=\"create\",controller=\"api/v1/statuses\",quantile=\"0.99\"} 0.5",
        ] {
            assert!(text.contains(expected), "missing {expected} in {text}");
        }
        let prefixed = Collector::new("mastodon_").text();
        assert!(prefixed.contains("# HELP mastodon_collector_working"));
        assert!(prefixed.contains("mastodon_collector_working 0"));
        assert!(prefixed.contains("mastodon_collector_metrics_total 0"));

        let collector = Arc::new(Mutex::new(Collector::default()));
        let router = local_router(collector);
        let payload = concat!(
            r#"{"type":"web","queue_time":0.25,"default_labels":{"component":"edge"}}"#,
            r#"{"type":"web","timings":{"total_duration":0.5,"redis":{"duration":0.05}},"queue_time":0.1,"status":204,"default_labels":{"action":"show","controller":"health"}}"#,
            r#"{"type":"process","pid":7,"hostname":"host","metric_labels":{"type":"puma"},"rss":42,"major_gc_ops_total":3}"#,
            r#"{"type":"active_record","pid":7,"hostname":"host","metric_labels":{"pool_name":"primary","type":"puma"},"connections":5,"busy":2}"#,
            r#"{"type":"puma","phase":0,"busy_threads":2,"running_threads":3}"#,
            r#"{"type":"sidekiq","name":"ExampleWorker","queue":"default","success":true,"shutdown":false,"duration":0.75}"#,
            r#"{"type":"sidekiq_process","process":{"busy":4,"concurrency":25,"labels":{"hostname":"host","queues":"default"}}}"#,
            r#"{"type":"sidekiq_queue","queues":[{"backlog":6,"latency_seconds":2,"labels":{"queue":"default"}}]}"#,
            r#"{"type":"sidekiq_stats","stats":{"dead_size":1,"enqueued":6,"failed":2,"processed":8,"processes_size":1,"retry_size":3,"scheduled_size":4,"workers_size":5}}"#
        );
        let sent = router
            .clone()
            .oneshot(
                Request::post("/send-metrics")
                    .body(Body::from_stream(stream::iter(
                        payload
                            .as_bytes()
                            .chunks(17)
                            .map(Bytes::copy_from_slice)
                            .map(Ok::<_, Infallible>)
                            .collect::<Vec<_>>(),
                    )))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(sent.status(), StatusCode::OK);
        let metrics = router
            .clone()
            .oneshot(Request::get("/metrics").body(Body::empty()).unwrap())
            .await
            .unwrap();
        let metrics = to_bytes(metrics.into_body(), usize::MAX).await.unwrap();
        let metrics = String::from_utf8(metrics.to_vec()).unwrap();
        assert!(metrics.contains("collector_metrics_total 9"));
        assert!(metrics.contains("collector_sessions_total 1"));
        assert!(metrics.contains("collector_working 1"));
        assert!(metrics.contains("http_requests_total{component=\"edge\",status=\"\"} 1"));
        assert!(metrics.contains(
            "http_request_queue_duration_seconds{component=\"edge\",quantile=\"0.99\"} 0.25"
        ));
        assert!(metrics.contains(
            "http_requests_total{action=\"show\",controller=\"health\",status=\"204\"} 1"
        ));
        for expected in [
            "http_request_redis_duration_seconds{action=\"show\",controller=\"health\",quantile=\"0.99\"} 0.05",
            "rss{hostname=\"host\",pid=\"7\",type=\"puma\"} 42",
            "major_gc_ops_total{hostname=\"host\",pid=\"7\",type=\"puma\"} 3",
            "active_record_connection_pool_connections{hostname=\"host\",pid=\"7\",pool_name=\"primary\",type=\"puma\"} 5",
            "puma_busy_threads{phase=\"0\"} 2",
            "sidekiq_jobs_total{job_name=\"ExampleWorker\",queue=\"default\"} 1",
            "sidekiq_job_duration_seconds{job_name=\"ExampleWorker\",quantile=\"0.99\",queue=\"default\"} 0.75",
            "sidekiq_process_concurrency{hostname=\"host\",queues=\"default\"} 25",
            "sidekiq_queue_backlog{queue=\"default\"} 6",
            "sidekiq_stats_workers_size 5",
        ] {
            assert!(metrics.contains(expected), "missing {expected} in {metrics}");
        }

        let missing = router
            .oneshot(Request::get("/unknown").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
        assert_eq!(
            to_bytes(missing.into_body(), usize::MAX).await.unwrap(),
            "Not Found! The Prometheus Ruby Exporter only listens on /ping, /metrics and /send-metrics"
        );
    }

    #[tokio::test]
    async fn serve_reports_bind_failures() {
        let wildcard = bind_listener("ALL", 0).await.unwrap();
        let address = wildcard.local_addr().unwrap();
        assert!(address.ip().is_ipv6() && address.ip().is_unspecified());
        tokio::net::TcpStream::connect(("127.0.0.1", address.port()))
            .await
            .unwrap();

        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let error = serve("127.0.0.1", port, "mastodon_").await.unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::AddrInUse);
    }

    #[tokio::test]
    async fn remote_client_reuses_a_chunked_upload_and_flushes_it() {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let received = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            stream.read_to_end(&mut request).await.unwrap();
            String::from_utf8(request).unwrap()
        });
        let sender = start_remote_client("127.0.0.1".to_owned(), port);
        sender
            .send(RemoteCommand::Metric(r#"{"a":1}"#.to_owned()))
            .await
            .unwrap();
        sender
            .send(RemoteCommand::Metric(r#"{"b":2}"#.to_owned()))
            .await
            .unwrap();
        let (done, flushed) = oneshot::channel();
        sender.send(RemoteCommand::Flush(done)).await.unwrap();
        flushed.await.unwrap();
        let request = received.await.unwrap();
        assert_eq!(request.matches("POST /send-metrics").count(), 1);
        assert!(request.contains("Transfer-Encoding: chunked\r\n"));
        assert!(request.contains("7\r\n{\"a\":1}\r\n7\r\n{\"b\":2}\r\n0\r\n\r\n"));
    }
}
