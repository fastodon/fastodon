use std::sync::Arc;
use std::time::Duration;

use mastodon_streaming::{
    app::{api_router, router, AppState},
    database::Database,
    env::Env,
    metrics::StreamingMetrics,
    redis as redis_config, redis_runtime,
    subscriptions::SubscriptionRegistry,
};
use redis::AsyncCommands;
use tokio::sync::Mutex;

const DB_URL: &str = "postgresql://localhost/mastodon_test";
const REDIS_URL: &str = "redis://127.0.0.1:6379";

const ACCOUNT_ID: i64 = 900_101;
const BLOCKED_ACCOUNT_ID: i64 = 900_102;
const FRIENDLY_ACCOUNT_ID: i64 = 900_103;
const USER_ID: i64 = 900_110;
const TOKEN_ID: i64 = 900_130;
const TOKEN: &str = "http-integration-token";
const FILTER_ID: i64 = 900_140;

const KILL_ACCOUNT_ID: i64 = 900_201;
const KILL_USER_ID: i64 = 900_210;
const KILL_TOKEN_ID: i64 = 900_230;
const KILL_TOKEN: &str = "http-integration-kill-token";

struct TestServer {
    address: String,
    redis: redis::Client,
}

async fn boot() -> Option<TestServer> {
    boot_with(router).await
}

async fn boot_with(make_router: fn(AppState) -> axum::Router) -> Option<TestServer> {
    let db_url = std::env::var("TEST_DATABASE_URL").unwrap_or_else(|_| DB_URL.to_string());
    let redis_url = std::env::var("TEST_REDIS_URL").unwrap_or_else(|_| REDIS_URL.to_string());

    let pool = sqlx::postgres::PgPoolOptions::new()
        .acquire_timeout(Duration::from_secs(2))
        .connect(&db_url)
        .await
        .ok()?;

    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "DELETE FROM oauth_access_tokens WHERE id = {TOKEN_ID};
             DELETE FROM users WHERE id = {USER_ID};
             DELETE FROM blocks WHERE account_id = {ACCOUNT_ID};
             DELETE FROM custom_filters WHERE id = {FILTER_ID};
             DELETE FROM accounts WHERE id IN ({ACCOUNT_ID}, {BLOCKED_ACCOUNT_ID}, {FRIENDLY_ACCOUNT_ID});
             INSERT INTO accounts (id, username, domain, created_at, updated_at)
                 VALUES ({ACCOUNT_ID}, 'httptest', NULL, NOW(), NOW()),
                        ({BLOCKED_ACCOUNT_ID}, 'blocked', NULL, NOW(), NOW()),
                        ({FRIENDLY_ACCOUNT_ID}, 'friendly', NULL, NOW(), NOW());
             INSERT INTO users (id, account_id, email, disabled, created_at, updated_at)
                 VALUES ({USER_ID}, {ACCOUNT_ID}, 'httptest@example.com', FALSE, NOW(), NOW());
             INSERT INTO oauth_access_tokens (id, token, resource_owner_id, scopes, created_at)
                 VALUES ({TOKEN_ID}, '{TOKEN}', {USER_ID}, 'read', NOW());
             INSERT INTO blocks (account_id, target_account_id, created_at, updated_at)
                 VALUES ({ACCOUNT_ID}, {BLOCKED_ACCOUNT_ID}, NOW(), NOW());
             DELETE FROM oauth_access_tokens WHERE id = {KILL_TOKEN_ID};
             DELETE FROM users WHERE id = {KILL_USER_ID};
             DELETE FROM accounts WHERE id = {KILL_ACCOUNT_ID};
             INSERT INTO accounts (id, username, domain, created_at, updated_at)
                 VALUES ({KILL_ACCOUNT_ID}, 'killtest', NULL, NOW(), NOW());
             INSERT INTO users (id, account_id, email, disabled, created_at, updated_at)
                 VALUES ({KILL_USER_ID}, {KILL_ACCOUNT_ID}, 'killtest@example.com', FALSE, NOW(), NOW());
             INSERT INTO oauth_access_tokens (id, token, resource_owner_id, scopes, created_at)
                 VALUES ({KILL_TOKEN_ID}, '{KILL_TOKEN}', {KILL_USER_ID}, 'read', NOW());"
    )))
    .execute(&pool)
    .await
    .ok()?;

    let env: Env = [("REDIS_URL", redis_url.as_str())].into_iter().collect();
    let configuration = redis_config::config_from_env(&env).ok()?;
    let redis_connector = redis_config::create_client(&configuration).await.ok()?;
    let redis = redis_connector.connect().await.ok()?;
    let mut connection = tokio::time::timeout(
        Duration::from_secs(2),
        redis.get_multiplexed_async_connection(),
    )
    .await
    .ok()?
    .ok()?;
    redis::cmd("PING")
        .query_async::<String>(&mut connection)
        .await
        .ok()?;

    let registry = Arc::new(Mutex::new(SubscriptionRegistry::new(None)));
    let subscriber = redis_runtime::RedisSubscriber::spawn(&redis_connector, registry)
        .await
        .ok()?;

    let state = AppState::new(
        Database::new(pool),
        StreamingMetrics::new().ok()?,
        subscriber,
        redis_connector,
        mastodon_streaming::proxy::trusted_proxies(&Env::default()).unwrap(),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.ok()?;
    let address = listener.local_addr().ok()?.to_string();

    tokio::spawn(async move {
        let _ = axum::serve(listener, make_router(state)).await;
    });

    Some(TestServer { address, redis })
}

macro_rules! server {
    () => {
        match boot().await {
            Some(server) => server,
            None => {
                eprintln!("skipping: Postgres and/or Redis unavailable");
                return;
            }
        }
    };
}

async fn get(address: &str, path: &str) -> (u16, String, Vec<(String, String)>) {
    let url = format!("http://{address}{path}");
    let response = reqwest::get(&url).await.expect("request succeeds");
    let status = response.status().as_u16();
    let headers = response
        .headers()
        .iter()
        .map(|(name, value)| {
            (
                name.to_string(),
                value.to_str().unwrap_or_default().to_string(),
            )
        })
        .collect();
    let body = response.text().await.unwrap_or_default();
    (status, body, headers)
}

#[tokio::test]
async fn health_endpoint_matches_the_original() {
    let server = server!();
    let (status, body, headers) = get(&server.address, "/api/v1/streaming/health").await;

    assert_eq!(status, 200);
    assert_eq!(body, "OK");

    let header = |name: &str| {
        headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.clone())
            .unwrap_or_default()
    };
    assert_eq!(header("content-type"), "text/plain");
    assert_eq!(header("cache-control"), "private, no-store");
}

#[tokio::test]
async fn cors_preflight_matches_the_original() {
    let server = server!();
    let response = reqwest::Client::new()
        .request(
            reqwest::Method::OPTIONS,
            format!("http://{}/api/v1/streaming/user", server.address),
        )
        .header("Origin", "https://client.example")
        .header("Access-Control-Request-Method", "GET")
        .header("Access-Control-Request-Headers", "Authorization, X-Test")
        .send()
        .await
        .expect("preflight succeeds");

    assert_eq!(response.status(), 204);
    assert_eq!(
        response
            .headers()
            .get("access-control-allow-origin")
            .unwrap(),
        "*"
    );
    assert_eq!(
        response
            .headers()
            .get("access-control-allow-methods")
            .unwrap(),
        "GET,HEAD,PUT,PATCH,POST,DELETE"
    );
    assert_eq!(
        response
            .headers()
            .get("access-control-allow-headers")
            .unwrap(),
        "Authorization, X-Test"
    );
    assert_eq!(
        response.headers().get("vary").unwrap(),
        "Access-Control-Request-Headers"
    );
    assert_eq!(response.headers().get("content-length").unwrap(), "0");
    assert!(response.headers().contains_key("x-request-id"));
}

#[tokio::test]
async fn favicon_is_404_not_a_channel_lookup() {
    let server = server!();
    let (status, _, _) = get(&server.address, "/favicon.ico").await;
    assert_eq!(status, 404);
}

#[tokio::test]
async fn metrics_endpoint_exposes_primed_series() {
    let server = server!();
    let (status, body, headers) = get(&server.address, "/metrics").await;

    assert_eq!(status, 200);
    assert!(headers
        .iter()
        .any(|(key, value)| key == "cache-control" && value == "private, no-store"));

    assert!(
        headers.iter().any(|(key, value)| key == "content-type"
            && value == "text/plain; version=0.0.4; charset=utf-8"),
        "unexpected Content-Type: {:?}",
        headers.iter().find(|(key, _)| key == "content-type")
    );

    assert!(body.contains(r#"connected_clients{type="websocket"} 0"#));
    assert!(body.contains("redis_messages_received_total 0"));
    assert!(body.contains("pg_pool_total_connections"));
}

#[tokio::test]
async fn missing_token_is_rejected() {
    let server = server!();
    let (status, body, _) = get(&server.address, "/api/v1/streaming/user").await;

    assert_eq!(status, 401);
    assert_eq!(body, r#"{"error":"Missing access token"}"#);
}

#[tokio::test]
async fn invalid_token_is_rejected() {
    let server = server!();
    let (status, body, _) = get(
        &server.address,
        "/api/v1/streaming/user?access_token=definitely-not-valid",
    )
    .await;

    assert_eq!(status, 401);
    assert_eq!(body, r#"{"error":"Invalid access token"}"#);
}

#[tokio::test]
async fn unknown_channel_is_a_request_error() {
    let server = server!();
    let (status, body, _) = get(
        &server.address,
        &format!("/api/v1/streaming/nonsense?access_token={TOKEN}"),
    )
    .await;

    assert_eq!(status, 400);
    assert_eq!(body, r#"{"error":"Unknown channel requested"}"#);
}

#[tokio::test]
async fn server_sent_events_deliver_a_published_status() {
    use futures_util::StreamExt;

    let server = server!();
    let url = format!(
        "http://{}/api/v1/streaming/user?access_token={TOKEN}",
        server.address
    );

    let response = reqwest::get(&url).await.expect("stream opens");
    assert_eq!(response.status(), 200);
    assert_eq!(
        response
            .headers()
            .get("content-type")
            .and_then(|value| value.to_str().ok()),
        Some("text/event-stream")
    );

    let mut stream = response.bytes_stream();

    let first = tokio::time::timeout(Duration::from_secs(5), stream.next())
        .await
        .expect("preamble arrives")
        .expect("chunk present")
        .expect("chunk readable");
    assert_eq!(&first[..], b":)\n");

    let mut connection = server
        .redis
        .get_multiplexed_async_connection()
        .await
        .unwrap();
    let _: i64 = connection
        .publish(
            format!("timeline:{ACCOUNT_ID}"),
            r#"{"event":"update","payload":"{\"id\":\"99\"}"}"#,
        )
        .await
        .unwrap();

    let next = tokio::time::timeout(Duration::from_secs(5), stream.next())
        .await
        .expect("event arrives")
        .expect("chunk present")
        .expect("chunk readable");

    assert_eq!(
        String::from_utf8_lossy(&next),
        "event: update\ndata: {\"id\":\"99\"}\n\n"
    );
}

#[tokio::test]
async fn websocket_subscribes_and_receives_a_status() {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::{client::IntoClientRequest, http::HeaderValue, Message};

    let server = server!();
    let url = format!("ws://{}/api/v1/streaming/health", server.address);
    let mut request = url.into_client_request().unwrap();
    request
        .headers_mut()
        .insert("sec-websocket-protocol", HeaderValue::from_static(TOKEN));

    let (mut socket, response) = tokio_tungstenite::connect_async(request)
        .await
        .expect("websocket handshake succeeds");
    assert_eq!(response.status().as_u16(), 101);
    assert_eq!(
        response
            .headers()
            .get("sec-websocket-protocol")
            .and_then(|value| value.to_str().ok()),
        Some(TOKEN)
    );

    socket
        .send(Message::Text(
            r#"{"type":"subscribe","stream":"user"}"#.into(),
        ))
        .await
        .expect("subscribe sends");

    tokio::time::sleep(Duration::from_millis(400)).await;

    let mut connection = server
        .redis
        .get_multiplexed_async_connection()
        .await
        .unwrap();
    let _: i64 = connection
        .publish(
            format!("timeline:{ACCOUNT_ID}"),
            r#"{"event":"update","payload":"{\"id\":\"77\"}"}"#,
        )
        .await
        .unwrap();

    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mut received = None;
    while tokio::time::Instant::now() < deadline {
        match tokio::time::timeout(Duration::from_secs(1), socket.next()).await {
            Ok(Some(Ok(Message::Text(text)))) => {
                received = Some(text.to_string());
                break;
            }
            Ok(Some(Ok(_))) => continue,
            Ok(Some(Err(err))) => panic!("websocket error: {err}"),
            Ok(None) => break,
            Err(_) => continue,
        }
    }

    let received = received.expect("a text frame should arrive");

    assert_eq!(
        received,
        r#"{"stream":["user"],"event":"update","payload":"{\"id\":\"77\"}"}"#
    );
}

/// `mastodon server` mounts the streaming API on the web server's port, where every other path is
/// the web server's: the web app's WebSocket path has to reach streaming there too.
#[tokio::test]
async fn websocket_on_the_web_port_accepts_the_web_app_path() {
    use tokio_tungstenite::tungstenite::{client::IntoClientRequest, http::HeaderValue};

    let Some(server) = boot_with(|state| {
        api_router(state).fallback(|| async { axum::http::StatusCode::NOT_FOUND })
    })
    .await
    else {
        eprintln!("skipping: Postgres and/or Redis unavailable");
        return;
    };
    let url = format!("ws://{}/api/v1/streaming/?stream=user", server.address);
    let mut request = url.into_client_request().unwrap();
    request
        .headers_mut()
        .insert("sec-websocket-protocol", HeaderValue::from_static(TOKEN));

    let (_socket, response) = tokio_tungstenite::connect_async(request)
        .await
        .expect("websocket handshake succeeds");
    assert_eq!(response.status().as_u16(), 101);
}

#[tokio::test]
async fn websocket_rejects_a_bad_token_before_upgrading() {
    let server = server!();
    let url = format!("ws://{}/api/v1/streaming?access_token=nope", server.address);

    let result = tokio_tungstenite::connect_async(&url).await;
    assert!(result.is_err(), "handshake should be refused");
}

#[tokio::test]
async fn websocket_reports_subscription_errors_to_the_client() {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;

    let server = server!();
    let url = format!(
        "ws://{}/api/v1/streaming?access_token={TOKEN}",
        server.address
    );

    let (mut socket, _) = tokio_tungstenite::connect_async(&url)
        .await
        .expect("websocket handshake succeeds");

    socket
        .send(Message::Text(
            r#"{"type":"subscribe","stream":"hashtag"}"#.into(),
        ))
        .await
        .unwrap();

    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mut received = None;
    while tokio::time::Instant::now() < deadline {
        match tokio::time::timeout(Duration::from_secs(1), socket.next()).await {
            Ok(Some(Ok(Message::Text(text)))) => {
                received = Some(text.to_string());
                break;
            }
            Ok(Some(Ok(_))) => continue,
            _ => break,
        }
    }

    assert_eq!(
        received.expect("an error frame should arrive"),
        r#"{"error":"Missing tag name parameter","status":400}"#
    );
}

#[tokio::test]
async fn an_empty_stream_query_parameter_subscribes_to_nothing() {
    use futures_util::StreamExt;
    use tokio_tungstenite::tungstenite::Message;

    let server = server!();
    let url = format!(
        "ws://{}/api/v1/streaming?access_token={TOKEN}&stream=",
        server.address
    );

    let (mut socket, _) = tokio_tungstenite::connect_async(&url)
        .await
        .expect("websocket handshake succeeds");

    let received = match tokio::time::timeout(Duration::from_secs(2), socket.next()).await {
        Ok(Some(Ok(Message::Text(text)))) => Some(text.to_string()),
        _ => None,
    };

    assert_eq!(
        received, None,
        "an empty ?stream= must not produce an error frame"
    );
}

#[tokio::test]
async fn server_sent_events_subscribe_to_the_requested_channel() {
    use futures_util::StreamExt;

    let server = server!();
    let url = format!(
        "http://{}/api/v1/streaming/public?access_token={TOKEN}",
        server.address
    );

    let response = reqwest::get(&url).await.expect("stream opens");
    assert_eq!(response.status(), 200);
    let mut stream = response.bytes_stream();

    let first = tokio::time::timeout(Duration::from_secs(5), stream.next())
        .await
        .expect("preamble")
        .expect("chunk")
        .expect("readable");
    assert_eq!(&first[..], b":)\n");

    let mut connection = server
        .redis
        .get_multiplexed_async_connection()
        .await
        .unwrap();

    let _: i64 = connection
        .publish(
            format!("timeline:{ACCOUNT_ID}"),
            r#"{"event":"update","payload":{"id":"1","language":"en","account":{"id":"900103","username":"friendly","acct":"friendly"},"mentions":[]}}"#,
        )
        .await
        .unwrap();

    let _: i64 = connection
        .publish(
            "timeline:public",
            r#"{"event":"update","payload":{"id":"2","language":"en","account":{"id":"900103","username":"friendly","acct":"friendly"},"mentions":[]}}"#,
        )
        .await
        .unwrap();

    let next = tokio::time::timeout(Duration::from_secs(5), stream.next())
        .await
        .expect("event arrives")
        .expect("chunk")
        .expect("readable");
    let text = String::from_utf8_lossy(&next).to_string();

    assert!(
        text.contains(r#""id":"2""#),
        "expected the public-timeline status, got: {text}"
    );
}

#[tokio::test]
async fn blocked_accounts_are_filtered_out_of_the_stream() {
    use futures_util::StreamExt;

    let server = server!();
    let url = format!(
        "http://{}/api/v1/streaming/public?access_token={TOKEN}",
        server.address
    );

    let response = reqwest::get(&url).await.expect("stream opens");
    let mut stream = response.bytes_stream();

    let first = tokio::time::timeout(Duration::from_secs(5), stream.next())
        .await
        .expect("preamble")
        .expect("chunk")
        .expect("readable");
    assert_eq!(&first[..], b":)\n");

    let mut connection = server
        .redis
        .get_multiplexed_async_connection()
        .await
        .unwrap();

    let _: i64 = connection
        .publish(
            "timeline:public",
            format!(
                r#"{{"event":"update","payload":{{"id":"10","language":"en","account":{{"id":"{BLOCKED_ACCOUNT_ID}","username":"blocked","acct":"blocked"}},"mentions":[]}}}}"#
            ),
        )
        .await
        .unwrap();

    let _: i64 = connection
        .publish(
            "timeline:public",
            format!(
                r#"{{"event":"update","payload":{{"id":"11","language":"en","account":{{"id":"{FRIENDLY_ACCOUNT_ID}","username":"friendly","acct":"friendly"}},"mentions":[]}}}}"#
            ),
        )
        .await
        .unwrap();

    let next = tokio::time::timeout(Duration::from_secs(5), stream.next())
        .await
        .expect("event arrives")
        .expect("chunk")
        .expect("readable");
    let text = String::from_utf8_lossy(&next).to_string();

    assert!(
        !text.contains(r#""id":"10""#),
        "blocked account's status reached the client: {text}"
    );
    assert!(
        text.contains(r#""id":"11""#),
        "expected the unblocked status, got: {text}"
    );
}

#[tokio::test]
async fn custom_filter_cache_is_invalidated_by_the_system_channel() {
    use futures_util::StreamExt;

    let server = server!();
    let url = format!(
        "http://{}/api/v1/streaming/public?access_token={TOKEN}",
        server.address
    );
    let response = reqwest::get(&url).await.expect("stream opens");
    let mut stream = response.bytes_stream();
    let _ = tokio::time::timeout(Duration::from_secs(5), stream.next())
        .await
        .expect("preamble");

    let mut redis = server
        .redis
        .get_multiplexed_async_connection()
        .await
        .unwrap();
    let status = |id: &str| {
        format!(
            r#"{{"event":"update","payload":{{"id":"{id}","language":"en","spoiler_text":"","content":"cache needle","account":{{"id":"{FRIENDLY_ACCOUNT_ID}","username":"friendly","acct":"friendly"}},"mentions":[],"media_attachments":[]}}}}"#
        )
    };

    let _: i64 = redis
        .publish("timeline:public", status("cache-1"))
        .await
        .unwrap();
    let first = tokio::time::timeout(Duration::from_secs(5), stream.next())
        .await
        .expect("first status")
        .expect("chunk")
        .expect("readable");
    let first = String::from_utf8_lossy(&first);
    assert!(
        first.contains(r#""filtered":[]"#),
        "unexpected status: {first}"
    );

    let db_url = std::env::var("TEST_DATABASE_URL").unwrap_or_else(|_| DB_URL.to_string());
    let pool = sqlx::PgPool::connect(&db_url).await.unwrap();
    sqlx::query(
        "INSERT INTO custom_filters
            (id, account_id, phrase, context, action, created_at, updated_at)
         VALUES ($1, $2, 'Cache test', ARRAY['public'], 0, NOW(), NOW())",
    )
    .bind(FILTER_ID)
    .bind(ACCOUNT_ID)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO custom_filter_keywords
            (custom_filter_id, keyword, whole_word, created_at, updated_at)
         VALUES ($1, 'needle', FALSE, NOW(), NOW())",
    )
    .bind(FILTER_ID)
    .execute(&pool)
    .await
    .unwrap();

    let _: i64 = redis
        .publish("timeline:public", status("cache-2"))
        .await
        .unwrap();
    let second = tokio::time::timeout(Duration::from_secs(5), stream.next())
        .await
        .expect("second status")
        .expect("chunk")
        .expect("readable");
    let second = String::from_utf8_lossy(&second);
    assert!(
        second.contains(r#""filtered":[]"#),
        "cache was not reused: {second}"
    );

    let _: i64 = redis
        .publish(
            format!("timeline:system:{ACCOUNT_ID}"),
            r#"{"event":"filters_changed"}"#,
        )
        .await
        .unwrap();
    let _: i64 = redis
        .publish("timeline:public", status("cache-3"))
        .await
        .unwrap();
    let third = tokio::time::timeout(Duration::from_secs(5), stream.next())
        .await
        .expect("third status")
        .expect("chunk")
        .expect("readable");
    let third = String::from_utf8_lossy(&third);
    assert!(
        third.contains(r#""keyword_matches":["needle"]"#),
        "filters_changed did not refresh the cache: {third}"
    );

    sqlx::query("DELETE FROM custom_filters WHERE id = $1")
        .bind(FILTER_ID)
        .execute(&pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn subscribing_advertises_the_channel_to_rails() {
    use futures_util::StreamExt;

    let server = server!();
    let mut connection = server
        .redis
        .get_multiplexed_async_connection()
        .await
        .unwrap();

    let key = format!("subscribed:timeline:{ACCOUNT_ID}");
    let _: () = connection.del(&key).await.unwrap();

    let url = format!(
        "http://{}/api/v1/streaming/user?access_token={TOKEN}",
        server.address
    );
    let response = reqwest::get(&url).await.expect("stream opens");
    let mut stream = response.bytes_stream();

    let _preamble = tokio::time::timeout(Duration::from_secs(5), stream.next())
        .await
        .expect("preamble")
        .expect("chunk")
        .expect("readable");

    let mut exists = false;
    for _ in 0..100 {
        exists = connection.exists(&key).await.unwrap();
        if exists {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(exists, "Rails gates publication on {key}; it was never set");

    let ttl: i64 = connection.ttl(&key).await.unwrap();
    assert!(ttl > 0, "expected a TTL on {key}, got {ttl}");

    let _: () = connection.del(&key).await.unwrap();
}

#[tokio::test]
async fn responses_carry_a_request_id() {
    let server = server!();
    let (_, _, headers) = get(&server.address, "/api/v1/streaming/health").await;

    let id = headers
        .iter()
        .find(|(key, _)| key == "x-request-id")
        .map(|(_, value)| value.clone())
        .expect("X-Request-Id header should be present");
    assert_eq!(id.len(), 36, "expected a UUID, got {id:?}");

    let (status, _, headers) = get(&server.address, "/api/v1/streaming/user").await;
    assert_eq!(status, 401);
    assert!(headers.iter().any(|(key, _)| key == "x-request-id"));
}

#[tokio::test]
async fn a_client_supplied_request_id_is_ignored() {
    let server = server!();
    let client = reqwest::Client::new();
    let response = client
        .get(format!("http://{}/api/v1/streaming/health", server.address))
        .header("X-Request-Id", "forged-by-the-client")
        .send()
        .await
        .expect("request succeeds");

    let id = response
        .headers()
        .get("x-request-id")
        .and_then(|value| value.to_str().ok())
        .expect("X-Request-Id header should be present");

    assert_ne!(id, "forged-by-the-client");
    assert_eq!(id.len(), 36, "expected a freshly minted UUID, got {id:?}");

    let second = client
        .get(format!("http://{}/api/v1/streaming/health", server.address))
        .header("X-Request-Id", "forged-by-the-client")
        .send()
        .await
        .expect("request succeeds");

    assert_ne!(
        second
            .headers()
            .get("x-request-id")
            .unwrap()
            .to_str()
            .unwrap(),
        id
    );
}

#[tokio::test]
async fn revoking_a_token_terminates_an_event_stream() {
    use futures_util::StreamExt;

    let server = server!();
    let url = format!(
        "http://{}/api/v1/streaming/user?access_token={KILL_TOKEN}",
        server.address
    );

    let response = reqwest::get(&url).await.expect("stream opens");
    let mut stream = response.bytes_stream();

    let preamble = tokio::time::timeout(Duration::from_secs(5), stream.next())
        .await
        .expect("preamble")
        .expect("chunk")
        .expect("readable");
    assert_eq!(&preamble[..], b":)\n");

    tokio::time::sleep(Duration::from_millis(300)).await;

    let mut connection = server
        .redis
        .get_multiplexed_async_connection()
        .await
        .unwrap();
    let _: i64 = connection
        .publish(
            format!("timeline:access_token:{KILL_TOKEN_ID}"),
            r#"{"event":"kill"}"#,
        )
        .await
        .unwrap();

    let ended = tokio::time::timeout(Duration::from_secs(5), async {
        while let Some(chunk) = stream.next().await {
            if chunk.is_err() {
                break;
            }
        }
    })
    .await;

    assert!(
        ended.is_ok(),
        "stream should have ended after the token was revoked"
    );
}

#[tokio::test]
async fn suspending_an_account_terminates_an_event_stream() {
    use futures_util::StreamExt;

    let server = server!();
    let url = format!(
        "http://{}/api/v1/streaming/user?access_token={KILL_TOKEN}",
        server.address
    );

    let response = reqwest::get(&url).await.expect("stream opens");
    let mut stream = response.bytes_stream();

    let _preamble = tokio::time::timeout(Duration::from_secs(5), stream.next())
        .await
        .expect("preamble")
        .expect("chunk")
        .expect("readable");

    tokio::time::sleep(Duration::from_millis(300)).await;

    let mut connection = server
        .redis
        .get_multiplexed_async_connection()
        .await
        .unwrap();
    let _: i64 = connection
        .publish(
            format!("timeline:system:{KILL_ACCOUNT_ID}"),
            r#"{"event":"kill"}"#,
        )
        .await
        .unwrap();

    let ended = tokio::time::timeout(Duration::from_secs(5), async {
        while let Some(chunk) = stream.next().await {
            if chunk.is_err() {
                break;
            }
        }
    })
    .await;

    assert!(ended.is_ok(), "stream should have ended on suspension");
}
