use std::sync::Arc;

use prometheus::{IntCounterVec, IntGauge, IntGaugeVec, Opts, Registry, TextEncoder};

use crate::channels::Channel;

pub const DESTINATION_TYPES: [&str; 2] = ["websocket", "eventsource"];

#[derive(Clone)]
pub struct StreamingMetrics {
    pub registry: Arc<Registry>,
    pub connected_clients: IntGaugeVec,
    pub connected_channels: IntGaugeVec,
    pub redis_subscriptions: IntGauge,
    pub redis_messages_received: prometheus::IntCounter,
    pub messages_sent: IntCounterVec,
    pub pg_pool_total: IntGauge,
    pub pg_pool_idle: IntGauge,
    pub pg_pool_waiting: IntGauge,
}

impl StreamingMetrics {
    pub fn new() -> Result<Self, prometheus::Error> {
        let registry = Registry::new();

        #[cfg(target_os = "linux")]
        registry.register(Box::new(
            prometheus::process_collector::ProcessCollector::for_self(),
        ))?;

        let pg_pool_total = IntGauge::new(
            "pg_pool_total_connections",
            "The total number of clients existing within the pool",
        )?;
        let pg_pool_idle = IntGauge::new(
            "pg_pool_idle_connections",
            "The number of clients which are not checked out but are currently idle in the pool",
        )?;
        let pg_pool_waiting = IntGauge::new(
            "pg_pool_waiting_queries",
            "The number of queued requests waiting on a client when all clients are checked out",
        )?;

        let connected_clients = IntGaugeVec::new(
            Opts::new(
                "connected_clients",
                "The number of clients connected to the streaming server",
            ),
            &["type"],
        )?;
        let connected_channels = IntGaugeVec::new(
            Opts::new(
                "connected_channels",
                "The number of channels the streaming server is streaming to",
            ),
            &["type", "channel"],
        )?;
        let redis_subscriptions = IntGauge::new(
            "redis_subscriptions",
            "The number of Redis channels the streaming server is subscribed to",
        )?;
        let redis_messages_received = prometheus::IntCounter::new(
            "redis_messages_received_total",
            "The total number of messages the streaming server has received from redis subscriptions",
        )?;
        let messages_sent = IntCounterVec::new(
            Opts::new(
                "messages_sent_total",
                "The total number of messages the streaming server sent to clients per connection type",
            ),
            &["type"],
        )?;

        for collector in [
            &pg_pool_total,
            &pg_pool_idle,
            &pg_pool_waiting,
            &redis_subscriptions,
        ] {
            registry.register(Box::new(collector.clone()))?;
        }
        registry.register(Box::new(connected_clients.clone()))?;
        registry.register(Box::new(connected_channels.clone()))?;
        registry.register(Box::new(redis_messages_received.clone()))?;
        registry.register(Box::new(messages_sent.clone()))?;

        redis_subscriptions.set(0);
        for destination in DESTINATION_TYPES {
            connected_clients.with_label_values(&[destination]).set(0);
        }

        for channel in Channel::ALL {
            for destination in DESTINATION_TYPES {
                connected_channels
                    .with_label_values(&[destination, channel.as_str()])
                    .set(0);
            }
        }

        redis_messages_received.inc_by(0);
        for destination in DESTINATION_TYPES {
            messages_sent.with_label_values(&[destination]).inc_by(0);
        }

        Ok(Self {
            registry: Arc::new(registry),
            connected_clients,
            connected_channels,
            redis_subscriptions,
            redis_messages_received,
            messages_sent,
            pg_pool_total,
            pg_pool_idle,
            pg_pool_waiting,
        })
    }

    pub fn encode(&self) -> Result<String, prometheus::Error> {
        TextEncoder::new().encode_to_string(&self.registry.gather())
    }
}

pub const METRICS_CONTENT_TYPE: &str = "text/plain; version=0.0.4; charset=utf-8";

pub const METRICS_CACHE_CONTROL: &str = "private, no-store";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn primes_every_series_at_zero() {
        let metrics = StreamingMetrics::new().unwrap();
        let output = metrics.encode().unwrap();

        assert!(output.contains(r#"connected_clients{type="websocket"} 0"#));
        assert!(output.contains(r#"connected_clients{type="eventsource"} 0"#));
        assert!(output.contains(r#"messages_sent_total{type="websocket"} 0"#));
        assert!(output.contains(r#"messages_sent_total{type="eventsource"} 0"#));
        assert!(output.contains("redis_subscriptions 0"));
        assert!(output.contains("redis_messages_received_total 0"));
    }

    #[test]
    fn primes_every_channel_for_both_destinations() {
        let metrics = StreamingMetrics::new().unwrap();
        let output = metrics.encode().unwrap();

        for channel in Channel::ALL {
            let channel = channel.as_str();
            for destination in DESTINATION_TYPES {
                let series =
                    format!(r#"connected_channels{{channel="{channel}",type="{destination}"}} 0"#);
                assert!(output.contains(&series), "missing series: {series}");
            }
        }
    }

    #[test]
    fn exposes_the_documented_metric_names() {
        let metrics = StreamingMetrics::new().unwrap();
        let output = metrics.encode().unwrap();

        for name in [
            "pg_pool_total_connections",
            "pg_pool_idle_connections",
            "pg_pool_waiting_queries",
            "connected_clients",
            "connected_channels",
            "redis_subscriptions",
            "redis_messages_received_total",
            "messages_sent_total",
        ] {
            assert!(output.contains(name), "missing metric: {name}");
        }
    }

    #[test]
    fn counters_and_gauges_move() {
        let metrics = StreamingMetrics::new().unwrap();

        metrics
            .connected_clients
            .with_label_values(&["websocket"])
            .inc();
        metrics
            .messages_sent
            .with_label_values(&["websocket"])
            .inc();
        metrics.redis_subscriptions.set(3);

        let output = metrics.encode().unwrap();
        assert!(output.contains(r#"connected_clients{type="websocket"} 1"#));
        assert!(output.contains(r#"messages_sent_total{type="websocket"} 1"#));
        assert!(output.contains("redis_subscriptions 3"));
    }

    #[test]
    fn system_is_a_primed_channel_even_though_it_has_no_path() {
        let metrics = StreamingMetrics::new().unwrap();
        let output = metrics.encode().unwrap();
        assert!(output.contains(r#"connected_channels{channel="system",type="websocket"} 0"#));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn exposes_process_metrics_from_the_application_registry() {
        let output = StreamingMetrics::new().unwrap().encode().unwrap();
        assert!(output.contains("process_cpu_seconds"));
        assert!(output.contains("process_resident_memory_bytes"));
    }
}
