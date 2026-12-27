use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use mastodon_streaming::env::Env;
use mastodon_streaming::redis::create_client;
use mastodon_streaming::redis::{config_from_env, RedisConfiguration};
use mastodon_streaming::redis_runtime::RedisSubscriber;
use mastodon_streaming::subscriptions::{
    heartbeat_key, Listener, ListenerId, SubscriptionRegistry, HEARTBEAT_EXPIRY_SECS,
};
use redis::AsyncCommands;
use serde_json::Value;
use tokio::sync::Mutex;

const DEFAULT_URL: &str = "redis://127.0.0.1:6379";

const TEST_PREFIX: &str = "mastodon-streaming-test";

fn test_config() -> RedisConfiguration {
    let url = std::env::var("TEST_REDIS_URL").unwrap_or_else(|_| DEFAULT_URL.to_string());
    let env: Env = [("REDIS_URL", url.as_str())].into_iter().collect();
    config_from_env(&env).expect("test Redis config parses")
}

async fn reachable_client() -> Option<redis::Client> {
    let connector = create_client(&test_config()).await.ok()?;
    let client = connector.connect().await.ok()?;
    let mut connection = tokio::time::timeout(
        Duration::from_secs(2),
        client.get_multiplexed_async_connection(),
    )
    .await
    .ok()?
    .ok()?;

    redis::cmd("PING")
        .query_async::<String>(&mut connection)
        .await
        .ok()?;

    Some(client)
}

macro_rules! redis_client {
    () => {
        match reachable_client().await {
            Some(client) => client,
            None => {
                eprintln!("skipping: no Redis reachable");
                return;
            }
        }
    };
}

fn collecting_listener() -> (Listener, Arc<Mutex<Vec<Value>>>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let handle = Arc::clone(&seen);
    let listener: Listener = Arc::new(move |value: &Value| {
        if let Ok(mut seen) = handle.try_lock() {
            seen.push(value.clone());
        }
    });
    (listener, seen)
}

async fn wait_for<F>(mut condition: F) -> bool
where
    F: FnMut() -> bool,
{
    for _ in 0..100 {
        if condition() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    false
}

#[tokio::test]
async fn delivers_published_messages_to_listeners() {
    let client = redis_client!();
    let channel = format!("{TEST_PREFIX}:deliver");

    let registry = Arc::new(Mutex::new(SubscriptionRegistry::default()));
    let subscriber = RedisSubscriber::spawn(&client, Arc::clone(&registry))
        .await
        .expect("subscriber starts");

    let (listener, seen) = collecting_listener();
    let action = registry
        .lock()
        .await
        .subscribe(&channel, ListenerId(1), listener);
    subscriber.apply(action);

    tokio::time::sleep(Duration::from_millis(150)).await;

    let mut connection = client.get_multiplexed_async_connection().await.unwrap();
    let _: i64 = connection
        .publish(&channel, r#"{"event":"update","payload":"hello"}"#)
        .await
        .unwrap();

    let received = wait_for(|| {
        seen.try_lock()
            .map(|seen| !seen.is_empty())
            .unwrap_or(false)
    })
    .await;
    assert!(received, "message should reach the listener");

    let seen = seen.lock().await;
    assert_eq!(seen[0]["event"], "update");
    assert_eq!(seen[0]["payload"], "hello");
}

#[tokio::test]
async fn stops_delivering_after_unsubscribe() {
    let client = redis_client!();
    let channel = format!("{TEST_PREFIX}:unsub");

    let registry = Arc::new(Mutex::new(SubscriptionRegistry::default()));
    let subscriber = RedisSubscriber::spawn(&client, Arc::clone(&registry))
        .await
        .expect("subscriber starts");

    let (listener, seen) = collecting_listener();
    let action = registry
        .lock()
        .await
        .subscribe(&channel, ListenerId(1), listener);
    subscriber.apply(action);
    tokio::time::sleep(Duration::from_millis(150)).await;

    let mut connection = client.get_multiplexed_async_connection().await.unwrap();
    let _: i64 = connection
        .publish(&channel, r#"{"event":"first"}"#)
        .await
        .unwrap();
    assert!(wait_for(|| seen.try_lock().map(|s| s.len() == 1).unwrap_or(false)).await);

    let action = registry.lock().await.unsubscribe(&channel, ListenerId(1));
    subscriber.apply(action);
    tokio::time::sleep(Duration::from_millis(150)).await;

    let _: i64 = connection
        .publish(&channel, r#"{"event":"second"}"#)
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;

    let seen = seen.lock().await;
    assert_eq!(seen.len(), 1, "no further messages after unsubscribe");
    assert_eq!(seen[0]["event"], "first");
}

#[tokio::test]
async fn fans_out_to_every_listener_on_a_channel() {
    let client = redis_client!();
    let channel = format!("{TEST_PREFIX}:fanout");

    let registry = Arc::new(Mutex::new(SubscriptionRegistry::default()));
    let subscriber = RedisSubscriber::spawn(&client, Arc::clone(&registry))
        .await
        .expect("subscriber starts");

    let first_calls = Arc::new(AtomicUsize::new(0));
    let second_calls = Arc::new(AtomicUsize::new(0));

    for (id, calls) in [(1, &first_calls), (2, &second_calls)] {
        let handle = Arc::clone(calls);
        let listener: Listener = Arc::new(move |_| {
            handle.fetch_add(1, Ordering::SeqCst);
        });
        let action = registry
            .lock()
            .await
            .subscribe(&channel, ListenerId(id), listener);
        subscriber.apply(action);
    }

    tokio::time::sleep(Duration::from_millis(150)).await;

    let mut connection = client.get_multiplexed_async_connection().await.unwrap();
    let _: i64 = connection
        .publish(&channel, r#"{"event":"update"}"#)
        .await
        .unwrap();

    assert!(wait_for(|| first_calls.load(Ordering::SeqCst) == 1).await);
    assert!(wait_for(|| second_calls.load(Ordering::SeqCst) == 1).await);
}

#[tokio::test]
async fn malformed_payloads_are_dropped_not_fatal() {
    let client = redis_client!();
    let channel = format!("{TEST_PREFIX}:malformed");

    let registry = Arc::new(Mutex::new(SubscriptionRegistry::default()));
    let subscriber = RedisSubscriber::spawn(&client, Arc::clone(&registry))
        .await
        .expect("subscriber starts");

    let (listener, seen) = collecting_listener();
    let action = registry
        .lock()
        .await
        .subscribe(&channel, ListenerId(1), listener);
    subscriber.apply(action);
    tokio::time::sleep(Duration::from_millis(150)).await;

    let mut connection = client.get_multiplexed_async_connection().await.unwrap();

    let _: i64 = connection
        .publish(&channel, "not json at all")
        .await
        .unwrap();
    let _: i64 = connection.publish(&channel, "null").await.unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(seen.lock().await.is_empty());

    let _: i64 = connection
        .publish(&channel, r#"{"event":"ok"}"#)
        .await
        .unwrap();
    assert!(wait_for(|| seen.try_lock().map(|s| s.len() == 1).unwrap_or(false)).await);
}

#[tokio::test]
async fn heartbeat_sets_a_key_with_the_expected_ttl() {
    let client = redis_client!();
    let channel = format!("{TEST_PREFIX}:heartbeat");

    let handle = mastodon_streaming::redis_runtime::subscription_heartbeat(
        mastodon_streaming::redis_runtime::RedisCommands::new(&client),
        vec![channel.clone()],
        None,
    )
    .expect("heartbeat starts");

    let key = heartbeat_key(None, &channel);
    let mut connection = client.get_multiplexed_async_connection().await.unwrap();

    let arrived = {
        let mut found = false;
        for _ in 0..100 {
            let value: Option<String> = connection.get(&key).await.unwrap();
            if value.is_some() {
                found = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        found
    };
    assert!(
        arrived,
        "heartbeat should set the subscribed key immediately"
    );

    let value: String = connection.get(&key).await.unwrap();
    assert_eq!(value, "1");

    let ttl: i64 = connection.ttl(&key).await.unwrap();
    assert!(
        ttl > 0 && ttl <= HEARTBEAT_EXPIRY_SECS as i64,
        "ttl {ttl} should be within the three-interval expiry"
    );

    handle.abort();
    let _: () = connection.del(&key).await.unwrap();
}
