use std::collections::HashMap;

use serde_json::{Map, Value};

use crate::channels::{Channel, StreamParams};
use crate::subscriptions::ListenerId;
use crate::utils::{first_param, is_truthy};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientAction {
    Subscribe {
        stream: String,
        params: StreamParams,
    },
    Unsubscribe {
        stream: String,
        params: StreamParams,
    },
    Unknown,
}

pub fn parse_query_string(query: Option<&str>) -> Value {
    let mut parsed = Map::new();

    for (key, value) in url::form_urlencoded::parse(query.unwrap_or_default().as_bytes()).take(1000)
    {
        let value = Value::String(value.into_owned());
        match parsed.get_mut(key.as_ref()) {
            Some(Value::Array(values)) => values.push(value),
            Some(existing) => {
                let first = std::mem::take(existing);
                *existing = Value::Array(vec![first, value]);
            }
            None => {
                parsed.insert(key.into_owned(), value);
            }
        }
    }

    Value::Object(parsed)
}

pub fn stream_params_from(value: &Value) -> StreamParams {
    let get = |key: &str| {
        value
            .get(key)
            .and_then(first_param)
            .filter(|value| !value.is_empty())
    };

    StreamParams {
        list: get("list"),
        tag: get("tag"),
    }
}

pub fn only_media(value: &Value) -> bool {
    value
        .get("only_media")
        .and_then(first_param)
        .is_some_and(|value| is_truthy(&value))
}

pub fn parse_client_message(message: &str) -> Option<ClientAction> {
    let json = crate::subscriptions::parse_json(message)?;

    let stream = json.get("stream").and_then(first_param).unwrap_or_default();
    let params = stream_params_from(&json);

    match json.get("type").and_then(Value::as_str) {
        Some("subscribe") => Some(ClientAction::Subscribe { stream, params }),
        Some("unsubscribe") => Some(ClientAction::Unsubscribe { stream, params }),
        _ => Some(ClientAction::Unknown),
    }
}

#[derive(Debug)]
pub struct Subscription {
    pub channel: Channel,
    pub listener: ListenerId,
    pub heartbeat: Option<tokio::task::JoinHandle<()>>,
}

impl Subscription {
    pub fn stop_heartbeat(&self) {
        if let Some(heartbeat) = &self.heartbeat {
            heartbeat.abort();
        }
    }
}

pub fn subscription_key(channel_ids: &[String]) -> String {
    channel_ids.join(";")
}

pub fn channel_ids_from_key(key: &str) -> Vec<String> {
    key.split(';').map(String::from).collect()
}

#[derive(Debug, Default)]
pub struct SessionSubscriptions {
    subscriptions: HashMap<String, Subscription>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubscribeOutcome {
    AlreadySubscribed,
    Subscribed(String),
}

impl SessionSubscriptions {
    pub fn begin_subscribe(&self, channel_ids: &[String]) -> SubscribeOutcome {
        let key = subscription_key(channel_ids);

        if self.subscriptions.contains_key(&key) {
            SubscribeOutcome::AlreadySubscribed
        } else {
            SubscribeOutcome::Subscribed(key)
        }
    }

    pub fn insert(&mut self, key: String, subscription: Subscription) {
        self.subscriptions.insert(key, subscription);
    }

    pub fn remove(&mut self, channel_ids: &[String]) -> Option<Subscription> {
        self.subscriptions.remove(&subscription_key(channel_ids))
    }

    pub fn insert_system(
        &mut self,
        access_token_channel_id: String,
        system_channel_id: String,
        listener: ListenerId,
    ) {
        for channel_id in [access_token_channel_id, system_channel_id] {
            self.subscriptions.insert(
                channel_id,
                Subscription {
                    channel: Channel::System,
                    listener,
                    heartbeat: None,
                },
            );
        }
    }

    pub fn keys(&self) -> Vec<String> {
        self.subscriptions.keys().cloned().collect()
    }

    pub fn get(&self, key: &str) -> Option<&Subscription> {
        self.subscriptions.get(key)
    }

    pub fn len(&self) -> usize {
        self.subscriptions.len()
    }

    pub fn is_empty(&self) -> bool {
        self.subscriptions.is_empty()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeepAlive {
    pub is_alive: bool,
}

impl Default for KeepAlive {
    fn default() -> Self {
        Self { is_alive: true }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SweepDecision {
    Terminate,
    Ping,
}

impl KeepAlive {
    pub fn on_pong(&mut self) {
        self.is_alive = true;
    }

    pub fn sweep(&mut self) -> SweepDecision {
        if !self.is_alive {
            return SweepDecision::Terminate;
        }

        self.is_alive = false;
        SweepDecision::Ping
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_subscribe_messages() {
        let action = parse_client_message(r#"{"type":"subscribe","stream":"user"}"#).unwrap();
        assert_eq!(
            action,
            ClientAction::Subscribe {
                stream: "user".to_string(),
                params: StreamParams::default(),
            }
        );
    }

    #[test]
    fn parses_parameters_alongside_the_stream() {
        let action =
            parse_client_message(r#"{"type":"subscribe","stream":"hashtag","tag":"rust"}"#)
                .unwrap();
        assert_eq!(
            action,
            ClientAction::Subscribe {
                stream: "hashtag".to_string(),
                params: StreamParams {
                    tag: Some("rust".to_string()),
                    list: None,
                },
            }
        );
    }

    #[test]
    fn parses_unsubscribe_messages() {
        let action =
            parse_client_message(r#"{"type":"unsubscribe","stream":"list","list":"42"}"#).unwrap();
        assert_eq!(
            action,
            ClientAction::Unsubscribe {
                stream: "list".to_string(),
                params: StreamParams {
                    list: Some("42".to_string()),
                    tag: None,
                },
            }
        );
    }

    #[test]
    fn unknown_types_are_ignored() {
        assert_eq!(
            parse_client_message(r#"{"type":"explode","stream":"user"}"#).unwrap(),
            ClientAction::Unknown
        );
        assert_eq!(
            parse_client_message(r#"{"stream":"user"}"#).unwrap(),
            ClientAction::Unknown
        );
    }

    #[test]
    fn malformed_and_falsy_messages_are_dropped() {
        assert_eq!(parse_client_message("not json"), None);
        assert_eq!(parse_client_message("null"), None);
        assert_eq!(parse_client_message("0"), None);
        assert_eq!(parse_client_message(""), None);
    }

    #[test]
    fn first_param_takes_the_head_of_an_array() {
        assert_eq!(first_param(&json!(["a", "b"])).as_deref(), Some("a"));
        assert_eq!(first_param(&json!("a")).as_deref(), Some("a"));
        assert_eq!(first_param(&json!([])), None);
        assert_eq!(first_param(&json!(null)), None);
    }

    #[test]
    fn stream_can_arrive_as_an_array() {
        let action =
            parse_client_message(r#"{"type":"subscribe","stream":["user","ignored"]}"#).unwrap();
        assert_eq!(
            action,
            ClientAction::Subscribe {
                stream: "user".to_string(),
                params: StreamParams::default(),
            }
        );
    }

    #[test]
    fn query_strings_preserve_duplicate_values_in_order() {
        let query = parse_query_string(Some("stream=first&stream=second&tag=rust+lang&empty="));
        assert_eq!(query["stream"], json!(["first", "second"]));
        assert_eq!(query["tag"], "rust lang");
        assert_eq!(query["empty"], "");
        assert_eq!(parse_query_string(None), json!({}));
    }

    #[test]
    fn only_media_uses_js_truthiness() {
        assert!(only_media(&json!({ "only_media": "true" })));
        assert!(only_media(&json!({ "only_media": "1" })));
        assert!(!only_media(&json!({ "only_media": "0" })));
        assert!(!only_media(&json!({ "only_media": "false" })));
        assert!(!only_media(&json!({})));
    }

    #[test]
    fn subscription_keys_join_on_semicolons() {
        let ids = vec![
            "timeline:1".to_string(),
            "timeline:1:notifications".to_string(),
        ];
        assert_eq!(
            subscription_key(&ids),
            "timeline:1;timeline:1:notifications"
        );
        assert_eq!(channel_ids_from_key(&subscription_key(&ids)), ids);
    }

    #[test]
    fn duplicate_subscriptions_are_rejected() {
        let mut subscriptions = SessionSubscriptions::default();
        let ids = vec!["timeline:1".to_string()];

        let SubscribeOutcome::Subscribed(key) = subscriptions.begin_subscribe(&ids) else {
            panic!("first subscribe should proceed");
        };
        subscriptions.insert(
            key,
            Subscription {
                channel: Channel::User,
                listener: ListenerId(1),
                heartbeat: None,
            },
        );

        assert_eq!(
            subscriptions.begin_subscribe(&ids),
            SubscribeOutcome::AlreadySubscribed
        );
    }

    #[test]
    fn removing_returns_the_entry_once() {
        let mut subscriptions = SessionSubscriptions::default();
        let ids = vec!["timeline:1".to_string()];
        subscriptions.insert(
            subscription_key(&ids),
            Subscription {
                channel: Channel::User,
                listener: ListenerId(7),
                heartbeat: None,
            },
        );

        let removed = subscriptions.remove(&ids).unwrap();
        assert_eq!(removed.listener, ListenerId(7));
        assert_eq!(removed.channel, Channel::User);
        assert!(subscriptions.remove(&ids).is_none());
    }

    #[test]
    fn system_channels_register_two_entries_sharing_one_listener() {
        let mut subscriptions = SessionSubscriptions::default();
        subscriptions.insert_system(
            "timeline:access_token:5".to_string(),
            "timeline:system:9".to_string(),
            ListenerId(3),
        );

        assert_eq!(subscriptions.len(), 2);
        let access = subscriptions.get("timeline:access_token:5").unwrap();
        let system = subscriptions.get("timeline:system:9").unwrap();
        assert_eq!(access.listener, system.listener);
        assert_eq!(access.channel, Channel::System);
        assert!(access.heartbeat.is_none());
    }

    #[test]
    fn system_keys_split_back_to_a_single_channel() {
        assert_eq!(
            channel_ids_from_key("timeline:access_token:5"),
            vec!["timeline:access_token:5"]
        );
    }

    #[test]
    fn keep_alive_pings_then_terminates() {
        let mut keep_alive = KeepAlive::default();
        assert!(keep_alive.is_alive);

        assert_eq!(keep_alive.sweep(), SweepDecision::Ping);
        assert!(!keep_alive.is_alive);

        assert_eq!(keep_alive.sweep(), SweepDecision::Terminate);
    }

    #[test]
    fn a_pong_keeps_the_connection_alive() {
        let mut keep_alive = KeepAlive::default();

        assert_eq!(keep_alive.sweep(), SweepDecision::Ping);
        keep_alive.on_pong();
        assert_eq!(keep_alive.sweep(), SweepDecision::Ping);
    }
}
