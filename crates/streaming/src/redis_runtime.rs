use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use redis::AsyncCommands;
use tokio::sync::Mutex;

use crate::subscriptions::{
    heartbeat_key, RedisAction, SubscriptionRegistry, HEARTBEAT_EXPIRY_SECS,
    HEARTBEAT_INTERVAL_SECS,
};

pub struct RedisSubscriber {
    registry: Arc<Mutex<SubscriptionRegistry>>,
    commands: tokio::sync::mpsc::UnboundedSender<RedisAction>,
    messages_received: Arc<std::sync::atomic::AtomicU64>,
}

impl RedisSubscriber {
    pub async fn spawn(
        connector: impl Into<crate::redis::RedisConnector>,
        registry: Arc<Mutex<SubscriptionRegistry>>,
    ) -> Result<Self, String> {
        let (commands, mut rx) = tokio::sync::mpsc::unbounded_channel::<RedisAction>();
        let connector = connector.into();
        let loop_registry = Arc::clone(&registry);
        let messages_received = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let loop_counter = Arc::clone(&messages_received);

        tokio::spawn(async move {
            use futures_util::StreamExt;

            let mut desired = HashSet::<String>::new();

            'connection: loop {
                let client = match connector.connect().await {
                    Ok(client) => client,
                    Err(error) => {
                        tracing::error!(%error, "Redis Client Error!");
                        tokio::time::sleep(Duration::from_secs(1)).await;
                        continue;
                    }
                };
                let address = client.get_connection_info().addr().clone();
                let pubsub = match client.get_async_pubsub().await {
                    Ok(pubsub) => pubsub,
                    Err(error) => {
                        tracing::error!(%error, "Redis Client Error!");
                        tokio::time::sleep(Duration::from_secs(1)).await;
                        continue;
                    }
                };
                let (mut sink, mut stream) = pubsub.split();
                let mut topology = tokio::time::interval(Duration::from_secs(1));
                topology.tick().await;

                for channel in &desired {
                    if let Err(error) = sink.subscribe(channel).await {
                        tracing::error!(%error, %channel, "Redis Client Error!");
                        tokio::time::sleep(Duration::from_secs(1)).await;
                        continue 'connection;
                    }
                }

                loop {
                    tokio::select! {
                        command = rx.recv() => match command {
                            Some(RedisAction::Subscribe(channel)) => {
                                desired.insert(channel.clone());
                                if let Err(error) = sink.subscribe(&channel).await {
                                    tracing::error!(%error, %channel, "Redis Client Error!");
                                    continue 'connection;
                                }
                            }
                            Some(RedisAction::Unsubscribe(channel)) => {
                                desired.remove(&channel);
                                if let Err(error) = sink.unsubscribe(&channel).await {
                                    tracing::error!(%error, %channel, "Redis Client Error!");
                                    continue 'connection;
                                }
                            }
                            Some(RedisAction::None) => {}
                            None => break 'connection,
                        },
                        message = stream.next() => {
                            let Some(message) = message else {
                                tracing::error!("Redis subscription connection closed");
                                break;
                            };

                            loop_counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed);

                            let channel = message.get_channel_name().to_string();
                            let Ok(payload) = message.get_payload::<String>() else {
                                continue;
                            };

                            loop_registry.lock().await.dispatch(&channel, &payload);
                        }
                        _ = topology.tick(), if connector.is_sentinel() => {
                            match connector.connect().await {
                                Ok(client) if client.get_connection_info().addr() != &address => {
                                    break;
                                }
                                Ok(_) => {}
                                Err(error) => tracing::error!(%error, "Redis Client Error!"),
                            }
                        }
                    }
                }

                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        });

        Ok(Self {
            registry,
            commands,
            messages_received,
        })
    }

    pub fn apply(&self, action: RedisAction) {
        if !matches!(action, RedisAction::None) {
            let _ = self.commands.send(action);
        }
    }

    pub(crate) fn registry(&self) -> &Arc<Mutex<SubscriptionRegistry>> {
        &self.registry
    }

    pub(crate) fn messages_received(&self) -> u64 {
        self.messages_received
            .load(std::sync::atomic::Ordering::Relaxed)
    }
}

pub fn subscription_heartbeat(
    connector: impl Into<crate::redis::RedisConnector>,
    channels: Vec<String>,
    namespace: Option<String>,
) -> Result<tokio::task::JoinHandle<()>, String> {
    let connector = connector.into();

    Ok(tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(HEARTBEAT_INTERVAL_SECS));

        loop {
            interval.tick().await;

            let client = match connector.connect().await {
                Ok(client) => client,
                Err(error) => {
                    tracing::error!(%error, "Redis Client Error!");
                    continue;
                }
            };
            let mut connection = match client.get_multiplexed_async_connection().await {
                Ok(connection) => connection,
                Err(error) => {
                    tracing::error!(%error, "Redis Client Error!");
                    continue;
                }
            };

            for channel in &channels {
                let key = heartbeat_key(namespace.as_deref(), channel);
                if let Err(error) = connection
                    .set_ex::<_, _, ()>(&key, "1", HEARTBEAT_EXPIRY_SECS)
                    .await
                {
                    tracing::error!(%error, %key, "Redis Client Error!");
                }
            }
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn subscriber_startup_does_not_fail_while_redis_is_unavailable() {
        let client =
            crate::redis::RedisConnector::from(redis::Client::open("redis://127.0.0.1:1").unwrap());
        let registry = Arc::new(Mutex::new(SubscriptionRegistry::new(None)));

        let subscriber = tokio::time::timeout(
            Duration::from_millis(100),
            RedisSubscriber::spawn(&client, registry),
        )
        .await
        .expect("spawn must not wait for Redis")
        .expect("temporary connection failure is handled by the background task");

        subscriber.apply(RedisAction::Subscribe("timeline:test".to_owned()));
    }
}
