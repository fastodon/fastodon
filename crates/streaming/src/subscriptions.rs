use std::collections::HashMap;
use std::sync::Arc;

use serde_json::Value;

pub type Listener = Arc<dyn Fn(&Value) + Send + Sync>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ListenerId(pub u64);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RedisAction {
    Subscribe(String),
    Unsubscribe(String),
    None,
}

pub const HEARTBEAT_INTERVAL_SECS: u64 = 6 * 60;

pub const HEARTBEAT_EXPIRY_SECS: u64 = HEARTBEAT_INTERVAL_SECS * 3;

pub fn heartbeat_key(namespace: Option<&str>, channel: &str) -> String {
    redis_namespaced(namespace, &format!("subscribed:{channel}"))
}

pub fn redis_namespaced(namespace: Option<&str>, key_or_channel: &str) -> String {
    match namespace {
        Some(namespace) if !namespace.is_empty() => format!("{namespace}:{key_or_channel}"),
        _ => key_or_channel.to_string(),
    }
}

pub fn redis_unnamespaced(namespace: Option<&str>, channel: &str) -> String {
    match namespace {
        Some(namespace) if !namespace.is_empty() => channel
            .strip_prefix(&format!("{namespace}:"))
            .unwrap_or(channel)
            .to_string(),
        _ => channel.to_string(),
    }
}

pub fn parse_json(json: &str) -> Option<Value> {
    let value: Value = serde_json::from_str(json).ok()?;
    js_truthy(&value).then_some(value)
}

pub fn js_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(value) => value.as_f64().is_some_and(|value| value != 0.0),
        Value::String(value) => !value.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

#[derive(Default)]
pub struct SubscriptionRegistry {
    subs: HashMap<String, Vec<(ListenerId, Listener)>>,
    namespace: Option<String>,
}

impl SubscriptionRegistry {
    pub fn new(namespace: Option<String>) -> Self {
        Self {
            subs: HashMap::new(),
            namespace,
        }
    }

    fn namespace(&self) -> Option<&str> {
        self.namespace.as_deref()
    }

    pub fn subscribe(&mut self, channel: &str, id: ListenerId, listener: Listener) -> RedisAction {
        let listeners = self.subs.entry(channel.to_string()).or_default();
        let action = if listeners.is_empty() {
            RedisAction::Subscribe(redis_namespaced(self.namespace.as_deref(), channel))
        } else {
            RedisAction::None
        };

        listeners.push((id, listener));

        action
    }

    pub fn unsubscribe(&mut self, channel: &str, id: ListenerId) -> RedisAction {
        let Some(listeners) = self.subs.get_mut(channel) else {
            return RedisAction::None;
        };

        listeners.retain(|(listener_id, _)| *listener_id != id);

        if listeners.is_empty() {
            self.subs.remove(channel);
            RedisAction::Unsubscribe(redis_namespaced(self.namespace.as_deref(), channel))
        } else {
            RedisAction::None
        }
    }

    pub fn dispatch(&self, channel: &str, message: &str) -> usize {
        let key = redis_unnamespaced(self.namespace(), channel);

        let Some(callbacks) = self.subs.get(&key) else {
            return 0;
        };

        let Some(json) = parse_json(message) else {
            return 0;
        };

        for (_, callback) in callbacks {
            callback(&json);
        }

        callbacks.len()
    }

    pub fn channels(&self) -> Vec<&str> {
        self.subs.keys().map(String::as_str).collect()
    }

    pub fn listener_count(&self, channel: &str) -> usize {
        self.subs.get(channel).map_or(0, Vec::len)
    }

    pub fn is_empty(&self) -> bool {
        self.subs.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    fn counting_listener() -> (Listener, Arc<AtomicUsize>) {
        let calls = Arc::new(AtomicUsize::new(0));
        let handle = Arc::clone(&calls);
        let listener: Listener = Arc::new(move |_| {
            handle.fetch_add(1, Ordering::SeqCst);
        });
        (listener, calls)
    }

    #[test]
    fn namespacing_is_a_no_op_when_unset() {
        assert_eq!(redis_namespaced(None, "timeline:public"), "timeline:public");
        assert_eq!(
            redis_unnamespaced(None, "timeline:public"),
            "timeline:public"
        );
    }

    #[test]
    fn namespacing_round_trips() {
        let namespaced = redis_namespaced(Some("mastodon"), "timeline:public");
        assert_eq!(namespaced, "mastodon:timeline:public");
        assert_eq!(
            redis_unnamespaced(Some("mastodon"), &namespaced),
            "timeline:public"
        );
    }

    #[test]
    fn an_empty_namespace_round_trips_unlike_in_the_js() {
        assert_eq!(
            redis_namespaced(Some(""), "timeline:public"),
            "timeline:public"
        );
        assert_eq!(
            redis_unnamespaced(Some(""), "timeline:public"),
            "timeline:public"
        );
    }

    #[test]
    fn unnamespacing_is_the_inverse_of_namespacing() {
        for namespace in [None, Some(""), Some("mastodon"), Some("a:b")] {
            for channel in ["timeline:public", "timeline:1:notifications", ""] {
                let namespaced = redis_namespaced(namespace, channel);
                assert_eq!(
                    redis_unnamespaced(namespace, &namespaced),
                    channel,
                    "round trip failed for namespace {namespace:?} channel {channel:?}"
                );
            }
        }
    }

    #[test]
    fn parses_json_objects() {
        let value = parse_json(r#"{"event":"update","payload":"{}"}"#).unwrap();
        assert_eq!(value["event"], "update");
    }

    #[test]
    fn rejects_malformed_json() {
        assert_eq!(parse_json("not json"), None);
        assert_eq!(parse_json(""), None);
        assert_eq!(parse_json("{"), None);
    }

    #[test]
    fn rejects_falsy_json_values() {
        assert_eq!(parse_json("null"), None);
        assert_eq!(parse_json("false"), None);
        assert_eq!(parse_json("0"), None);
        assert_eq!(parse_json(r#""""#), None);

        assert!(parse_json("[]").is_some());
        assert!(parse_json("{}").is_some());
        assert!(parse_json("true").is_some());
        assert!(parse_json("1").is_some());
    }

    #[test]
    fn first_listener_triggers_a_subscribe() {
        let mut registry = SubscriptionRegistry::default();
        let (listener, _) = counting_listener();

        assert_eq!(
            registry.subscribe("timeline:1", ListenerId(1), Arc::clone(&listener)),
            RedisAction::Subscribe("timeline:1".to_string())
        );
        assert_eq!(
            registry.subscribe("timeline:1", ListenerId(2), listener),
            RedisAction::None
        );
        assert_eq!(registry.listener_count("timeline:1"), 2);
    }

    #[test]
    fn last_listener_triggers_an_unsubscribe() {
        let mut registry = SubscriptionRegistry::default();
        let (listener, _) = counting_listener();

        registry.subscribe("timeline:1", ListenerId(1), Arc::clone(&listener));
        registry.subscribe("timeline:1", ListenerId(2), listener);

        assert_eq!(
            registry.unsubscribe("timeline:1", ListenerId(1)),
            RedisAction::None
        );
        assert_eq!(
            registry.unsubscribe("timeline:1", ListenerId(2)),
            RedisAction::Unsubscribe("timeline:1".to_string())
        );
        assert!(registry.is_empty());
    }

    #[test]
    fn unsubscribing_an_unknown_channel_is_a_no_op() {
        let mut registry = SubscriptionRegistry::default();
        assert_eq!(
            registry.unsubscribe("timeline:nope", ListenerId(1)),
            RedisAction::None
        );
    }

    #[test]
    fn unsubscribing_an_unknown_listener_leaves_the_channel() {
        let mut registry = SubscriptionRegistry::default();
        let (listener, _) = counting_listener();
        registry.subscribe("timeline:1", ListenerId(1), listener);

        assert_eq!(
            registry.unsubscribe("timeline:1", ListenerId(99)),
            RedisAction::None
        );
        assert_eq!(registry.listener_count("timeline:1"), 1);
    }

    #[test]
    fn a_duplicate_registration_fires_twice() {
        let mut registry = SubscriptionRegistry::default();
        let (listener, calls) = counting_listener();

        registry.subscribe("timeline:1", ListenerId(1), Arc::clone(&listener));
        registry.subscribe("timeline:1", ListenerId(1), listener);

        registry.dispatch("timeline:1", r#"{"event":"update"}"#);
        assert_eq!(calls.load(Ordering::SeqCst), 2);

        assert_eq!(
            registry.unsubscribe("timeline:1", ListenerId(1)),
            RedisAction::Unsubscribe("timeline:1".to_string())
        );
    }

    #[test]
    fn dispatches_to_every_listener() {
        let mut registry = SubscriptionRegistry::default();
        let (first, first_calls) = counting_listener();
        let (second, second_calls) = counting_listener();

        registry.subscribe("timeline:1", ListenerId(1), first);
        registry.subscribe("timeline:1", ListenerId(2), second);

        assert_eq!(registry.dispatch("timeline:1", r#"{"event":"update"}"#), 2);
        assert_eq!(first_calls.load(Ordering::SeqCst), 1);
        assert_eq!(second_calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn dispatch_delivers_the_parsed_payload() {
        let mut registry = SubscriptionRegistry::default();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let handle = Arc::clone(&seen);
        let listener: Listener = Arc::new(move |value: &Value| {
            handle.lock().unwrap().push(value.clone());
        });

        registry.subscribe("timeline:1", ListenerId(1), listener);
        registry.dispatch("timeline:1", r#"{"event":"update","payload":"x"}"#);

        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0]["event"], "update");
    }

    #[test]
    fn dispatch_ignores_unknown_channels_and_bad_messages() {
        let mut registry = SubscriptionRegistry::default();
        let (listener, calls) = counting_listener();
        registry.subscribe("timeline:1", ListenerId(1), listener);

        assert_eq!(registry.dispatch("timeline:other", "{}"), 0);
        assert_eq!(registry.dispatch("timeline:1", "not json"), 0);
        assert_eq!(registry.dispatch("timeline:1", "null"), 0);
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn dispatch_unnamespaces_the_incoming_channel() {
        let mut registry = SubscriptionRegistry::new(Some("mastodon".to_string()));
        let (listener, calls) = counting_listener();

        assert_eq!(
            registry.subscribe("timeline:1", ListenerId(1), listener),
            RedisAction::Subscribe("mastodon:timeline:1".to_string())
        );

        registry.dispatch("mastodon:timeline:1", r#"{"event":"update"}"#);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn heartbeat_keys_and_timings() {
        assert_eq!(HEARTBEAT_INTERVAL_SECS, 360);
        assert_eq!(HEARTBEAT_EXPIRY_SECS, 1080);
        assert_eq!(
            heartbeat_key(None, "timeline:public"),
            "subscribed:timeline:public"
        );
        assert_eq!(
            heartbeat_key(Some("mastodon"), "timeline:public"),
            "mastodon:subscribed:timeline:public"
        );
    }
}
