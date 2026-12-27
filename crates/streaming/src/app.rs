use std::ops::Deref;
use std::sync::Arc;
use std::time::Duration;

use axum::{
    body::{Body, Bytes},
    extract::{
        ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade},
        ConnectInfo, Extension, FromRequestParts, RawQuery, Request, State,
    },
    http::{header, HeaderMap, HeaderValue, Method, StatusCode},
    response::{IntoResponse, Response},
    routing::{any, get},
    Router,
};
use serde_json::Value;
use tokio::sync::{mpsc, watch, Mutex};
use tracing::Instrument;

use crate::channels::{channel_from_path, check_scopes, Channel, StreamParams};
use crate::database::Database;
use crate::errors::{extract_status_and_message, StreamingError};
use crate::logging::{generate_request_id, sanitize_request_url};
use crate::metrics::{StreamingMetrics, METRICS_CACHE_CONTROL, METRICS_CONTENT_TYPE};
use crate::queries::{account_from_token, ResolvedAccount};
use crate::server::{
    http_error_body, sse_event, ws_error, ws_message, ws_unsubscribe_error, HEALTH_BODY,
    SSE_HEADERS, SSE_HEARTBEAT, SSE_HEARTBEAT_INTERVAL_MS, SSE_PREAMBLE, WS_BINARY_MESSAGE_REASON,
    WS_MAX_PAYLOAD_BYTES, WS_PING_INTERVAL_MS, WS_UNSUPPORTED_DATA,
};
use crate::session::{
    parse_client_message, ClientAction, KeepAlive, SessionSubscriptions, SubscribeOutcome,
    Subscription, SweepDecision,
};
use crate::stream_from::{
    build_listener_with_cache, invalidate_filter_cache, FilterCache, Transmit, Viewer,
};
use crate::subscriptions::ListenerId;

const OUTBOUND_QUEUE_CAPACITY: usize = 64;

struct Outbound<T> {
    sender: mpsc::Sender<T>,
    termination: watch::Sender<bool>,
}

impl<T> Clone for Outbound<T> {
    fn clone(&self) -> Self {
        Self {
            sender: self.sender.clone(),
            termination: self.termination.clone(),
        }
    }
}

impl<T> Outbound<T> {
    fn enqueue(&self, value: T) -> bool {
        match self.sender.try_send(value) {
            Ok(()) => true,
            Err(mpsc::error::TrySendError::Full(_) | mpsc::error::TrySendError::Closed(_)) => {
                self.terminate();
                false
            }
        }
    }

    fn terminate(&self) {
        self.termination.send_replace(true);
    }

    fn is_terminated(&self) -> bool {
        *self.termination.borrow()
    }

    fn termination_receiver(&self) -> watch::Receiver<bool> {
        self.termination.subscribe()
    }

    async fn closed(&self) {
        self.sender.closed().await;
    }
}

fn outbound_channel<T>(capacity: usize) -> (Outbound<T>, mpsc::Receiver<T>, watch::Receiver<bool>) {
    let (sender, receiver) = mpsc::channel(capacity);
    let (termination, terminated) = watch::channel(false);
    (
        Outbound {
            sender,
            termination,
        },
        receiver,
        terminated,
    )
}

async fn wait_for_termination(mut terminated: watch::Receiver<bool>) {
    let _ = terminated.wait_for(|value| *value).await;
}

#[derive(Clone)]
pub struct AppState(Arc<AppStateData>);

pub struct AppStateData {
    pool: Database,
    metrics: StreamingMetrics,
    redis: crate::redis_runtime::RedisSubscriber,
    redis_commands: Arc<crate::redis_runtime::RedisCommands>,
    trusted_proxies: Vec<crate::proxy::TrustedProxy>,
    next_listener_id: std::sync::atomic::AtomicU64,
    redis_metrics_position: std::sync::atomic::AtomicU64,
    ping_epoch: tokio::time::Instant,
}

impl Deref for AppState {
    type Target = AppStateData;

    fn deref(&self) -> &Self::Target {
        self.0.as_ref()
    }
}

impl AppState {
    pub fn new(
        pool: Database,
        metrics: StreamingMetrics,
        redis: crate::redis_runtime::RedisSubscriber,
        redis_client: impl Into<crate::redis::RedisConnector>,
        trusted_proxies: Vec<crate::proxy::TrustedProxy>,
    ) -> Self {
        let redis_metrics_position = metrics.redis_messages_received.get();
        Self(Arc::new(AppStateData {
            pool,
            metrics,
            redis,
            redis_commands: crate::redis_runtime::RedisCommands::new(redis_client),
            trusted_proxies,
            next_listener_id: std::sync::atomic::AtomicU64::new(1),
            redis_metrics_position: std::sync::atomic::AtomicU64::new(redis_metrics_position),
            ping_epoch: tokio::time::Instant::now() + Duration::from_millis(WS_PING_INTERVAL_MS),
        }))
    }

    fn client_address(
        &self,
        peer: Option<std::net::IpAddr>,
        headers: &HeaderMap,
    ) -> Option<std::net::IpAddr> {
        let forwarded_for = headers
            .get("x-forwarded-for")
            .and_then(|value| value.to_str().ok());

        peer.map(|peer| crate::proxy::client_address(peer, forwarded_for, &self.trusted_proxies))
    }

    fn start_heartbeat(&self, channel_ids: Vec<String>) -> Option<tokio::task::JoinHandle<()>> {
        crate::redis_runtime::subscription_heartbeat(self.redis_commands.clone(), channel_ids, None)
            .ok()
    }

    fn next_listener_id(&self) -> ListenerId {
        ListenerId(
            self.next_listener_id
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        )
    }

    fn next_ping_at(&self) -> tokio::time::Instant {
        let now = tokio::time::Instant::now();
        if now < self.ping_epoch {
            return self.ping_epoch;
        }
        let period = Duration::from_millis(WS_PING_INTERVAL_MS);
        let elapsed = now.duration_since(self.ping_epoch);
        let completed = elapsed.as_millis() / period.as_millis() + 1;
        self.ping_epoch + period * u32::try_from(completed).unwrap_or(u32::MAX)
    }
}

/// Streaming on its own port: its API, `/metrics`, and an error for any other path.
pub fn router(state: AppState) -> Router {
    with_layers(
        api_routes()
            .route("/favicon.ico", get(favicon))
            .route("/metrics", get(metrics_handler))
            .fallback(unknown_channel),
        state,
    )
}

/// Streaming on the web server's port: only its API. `/metrics` stays off the public port, and
/// every other path is the web server's.
pub fn api_router(state: AppState) -> Router {
    with_layers(api_routes(), state)
}

fn api_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/streaming/health", get(health))
        .route("/api/v1/streaming", any(unknown_channel))
        // The web app's WebSocket path: `{*splat}` doesn't match an empty tail, and on the web
        // server's port nothing else would.
        .route("/api/v1/streaming/", any(unknown_channel))
        .route("/api/v1/streaming/{*splat}", get(streaming))
}

fn with_layers(routes: Router<AppState>, state: AppState) -> Router {
    routes
        .layer(axum::middleware::from_fn(cors))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            websocket_intercept,
        ))
        .layer(axum::middleware::from_fn(request_id))
        .with_state(state)
}

fn is_websocket_upgrade(headers: &HeaderMap) -> bool {
    headers
        .get(header::UPGRADE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.eq_ignore_ascii_case("websocket"))
        && headers
            .get_all(header::CONNECTION)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .flat_map(|value| value.split(','))
            .any(|value| value.trim().eq_ignore_ascii_case("upgrade"))
}

async fn websocket_intercept(
    State(state): State<AppState>,
    request: Request,
    next: axum::middleware::Next,
) -> Response {
    if !is_websocket_upgrade(request.headers()) {
        return next.run(request).await;
    }

    let (mut parts, _) = request.into_parts();
    let state_for_extractor = state.clone();
    let upgrade = match WebSocketUpgrade::from_request_parts(&mut parts, &state_for_extractor).await
    {
        Ok(upgrade) => upgrade,
        Err(rejection) => return rejection.into_response(),
    };
    let request_id = parts
        .extensions
        .get::<RequestId>()
        .cloned()
        .unwrap_or_else(|| RequestId(generate_request_id()));
    let query = crate::session::parse_query_string(parts.uri.query());
    let guard = parts.extensions.get::<StreamGuard>().cloned();

    upgrade_websocket(
        state,
        request_id,
        query,
        parts.uri,
        parts.headers,
        upgrade,
        guard,
    )
    .await
}

/// Held for as long as a WebSocket stays open. A server that mounts streaming on its own port
/// puts one in the request, to keep the connection from timing out while the socket is quiet.
#[derive(Clone)]
pub struct StreamGuard(pub Arc<dyn std::any::Any + Send + Sync>);

async fn cors(request: Request, next: axum::middleware::Next) -> Response {
    if request.method() == Method::OPTIONS {
        let requested_headers = request
            .headers()
            .get(header::ACCESS_CONTROL_REQUEST_HEADERS)
            .cloned();
        let mut response = (StatusCode::NO_CONTENT, Body::new(ExplicitlyEmpty)).into_response();
        response.headers_mut().insert(
            header::ACCESS_CONTROL_ALLOW_ORIGIN,
            HeaderValue::from_static("*"),
        );
        response.headers_mut().insert(
            header::ACCESS_CONTROL_ALLOW_METHODS,
            HeaderValue::from_static("GET,HEAD,PUT,PATCH,POST,DELETE"),
        );
        response.headers_mut().insert(
            header::VARY,
            HeaderValue::from_static("Access-Control-Request-Headers"),
        );
        response
            .headers_mut()
            .insert(header::CONTENT_LENGTH, HeaderValue::from_static("0"));
        if let Some(requested_headers) =
            requested_headers.filter(|value| !value.as_bytes().is_empty())
        {
            response
                .headers_mut()
                .insert(header::ACCESS_CONTROL_ALLOW_HEADERS, requested_headers);
        }
        return response;
    }

    let mut response = next.run(request).await;
    response.headers_mut().insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("*"),
    );
    response
}

struct ExplicitlyEmpty;

impl http_body::Body for ExplicitlyEmpty {
    type Data = Bytes;
    type Error = std::convert::Infallible;

    fn poll_frame(
        self: std::pin::Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Result<http_body::Frame<Bytes>, Self::Error>>> {
        std::task::Poll::Ready(None)
    }

    fn is_end_stream(&self) -> bool {
        false
    }

    fn size_hint(&self) -> http_body::SizeHint {
        http_body::SizeHint::with_exact(0)
    }
}

#[derive(Clone)]
struct RequestId(String);

async fn request_id(mut request: Request, next: axum::middleware::Next) -> Response {
    let id = generate_request_id();
    request.extensions_mut().insert(RequestId(id.clone()));

    let mut response = next.run(request).await;

    if let Ok(value) = HeaderValue::from_str(&id) {
        response.headers_mut().insert("x-request-id", value);
    }

    response
}

async fn favicon() -> impl IntoResponse {
    StatusCode::NOT_FOUND
}

async fn health() -> impl IntoResponse {
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "text/plain"),
            (header::CACHE_CONTROL, "private, no-store"),
        ],
        HEALTH_BODY,
    )
}

async fn metrics_handler(State(state): State<AppState>) -> Response {
    state.metrics.pg_pool_total.set(state.pool.size());
    state.metrics.pg_pool_idle.set(state.pool.idle());
    state.metrics.pg_pool_waiting.set(state.pool.waiting());

    let received = state.redis.messages_received();
    let already_counted = state
        .redis_metrics_position
        .fetch_max(received, std::sync::atomic::Ordering::Relaxed);
    if received > already_counted {
        state
            .metrics
            .redis_messages_received
            .inc_by(received - already_counted);
    }
    state
        .metrics
        .redis_subscriptions
        .set(state.redis.registry().lock().await.channels().len() as i64);

    match state.metrics.encode() {
        Ok(body) => (
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, METRICS_CONTENT_TYPE),
                (header::CACHE_CONTROL, METRICS_CACHE_CONTROL),
            ],
            body,
        )
            .into_response(),
        Err(err) => {
            tracing::error!(error = %err, "Error collecting metrics");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                [(header::CACHE_CONTROL, METRICS_CACHE_CONTROL)],
            )
                .into_response()
        }
    }
}

fn token_from_headers(headers: &HeaderMap, query: &Value) -> Result<String, StreamingError> {
    let authorization = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok());
    let websocket_protocol = headers
        .get("sec-websocket-protocol")
        .and_then(|value| value.to_str().ok());
    let query_token = query
        .get("access_token")
        .filter(|value| crate::subscriptions::js_truthy(value))
        .map(|value| match value {
            Value::String(value) => value.clone(),
            value => value.to_string(),
        });

    crate::channels::token_from_request(authorization, query_token.as_deref(), websocket_protocol)
}

async fn authenticate(
    state: &AppState,
    headers: &HeaderMap,
    query: &Value,
) -> Result<ResolvedAccount, StreamingError> {
    let token = token_from_headers(headers, query)?;

    let mut conn = state.pool.acquire().await?;
    account_from_token(&mut *conn, &token).await
}

fn error_response(err: &StreamingError) -> Response {
    let (status_code, message) = extract_status_and_message(Some(err));

    (
        StatusCode::from_u16(status_code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
        [(header::CONTENT_TYPE, "application/json")],
        http_error_body(&message),
    )
        .into_response()
}

async fn streaming(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    RawQuery(raw_query): RawQuery,
    uri: axum::http::Uri,
    headers: HeaderMap,
    connect_info: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
) -> Response {
    let query = crate::session::parse_query_string(raw_query.as_deref());
    let path = uri.path().to_string();

    let peer = connect_info.map(|Extension(info)| info.0.ip());
    let client_ip = state.client_address(peer, &headers);
    let request_id = request_id.0;

    tracing::info!(
        url = %sanitize_request_url(&uri.to_string()),
        request_id = %request_id,
        client = ?client_ip,
        headers = ?crate::logging::redacted_headers(
            headers
                .iter()
                .filter_map(|(name, value)| Some((name.as_str(), value.to_str().ok()?)))
        ),
        "Streaming request"
    );

    let only_media = query
        .get("only_media")
        .is_some_and(crate::utils::is_truthy_value);

    let Some(channel) = channel_from_path(&path, only_media) else {
        return error_response(&StreamingError::Request(
            "Unknown channel requested".to_owned(),
        ));
    };

    let account = match authenticate(&state, &headers, &query).await {
        Ok(account) => account,
        Err(err) => return error_response(&err),
    };

    let params = crate::session::stream_params_from(&query);
    let resolved = match resolve(&state, &account, Some(channel), &params).await {
        Ok(resolved) => resolved,
        Err(err) => return error_response(&err),
    };
    let crate::channels::ResolvedChannel {
        channel_ids,
        options,
        ..
    } = resolved;

    let (tx, rx, terminated) =
        outbound_channel::<Result<Bytes, std::convert::Infallible>>(OUTBOUND_QUEUE_CAPACITY);

    let listener_id = state.next_listener_id();
    let sender = tx.clone();
    let sent = state
        .metrics
        .messages_sent
        .with_label_values(&["eventsource"]);
    let transmit: Transmit = Arc::new(move |event: &str, payload: &str| {
        sent.inc();
        sender.enqueue(Ok(Bytes::from(sse_event(event, payload))));
    });

    let filter_cache = FilterCache::default();
    let listener = build_listener_with_cache(
        state.pool.clone(),
        Viewer {
            account_id: account.account_id.parse().ok(),
            chosen_languages: account.chosen_languages,
        },
        options,
        transmit,
        filter_cache.clone(),
    );

    for channel_id in &channel_ids {
        let action = state.redis.registry().lock().await.subscribe(
            channel_id,
            listener_id,
            Arc::clone(&listener),
        );
        state.redis.apply(action);
    }

    let system_listener_id = state.next_listener_id();
    let access_token_channel = format!("timeline:access_token:{}", account.access_token_id);
    let system_channel = format!("timeline:system:{}", account.account_id);

    let terminator = tx.termination.clone();
    let system_listener: crate::subscriptions::Listener = Arc::new(
        move |value: &Value| match value.get("event").and_then(Value::as_str) {
            Some("kill") => {
                terminator.send_replace(true);
            }
            Some("filters_changed") => invalidate_filter_cache(&filter_cache),
            _ => {}
        },
    );

    for channel_id in [&access_token_channel, &system_channel] {
        let action = state.redis.registry().lock().await.subscribe(
            channel_id,
            system_listener_id,
            Arc::clone(&system_listener),
        );
        state.redis.apply(action);
    }

    state
        .metrics
        .connected_channels
        .with_label_values(&["eventsource", "system"])
        .add(2);

    state
        .metrics
        .connected_clients
        .with_label_values(&["eventsource"])
        .inc();
    state
        .metrics
        .connected_channels
        .with_label_values(&["eventsource", channel.as_str()])
        .inc();

    tx.enqueue(Ok(Bytes::from_static(SSE_PREAMBLE.as_bytes())));
    let subscription_heartbeat = state.start_heartbeat(channel_ids.clone());

    let heartbeat_tx = tx.clone();
    let heartbeat = tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_millis(SSE_HEARTBEAT_INTERVAL_MS));
        interval.tick().await;
        loop {
            interval.tick().await;
            if !heartbeat_tx.enqueue(Ok(Bytes::from_static(SSE_HEARTBEAT.as_bytes()))) {
                break;
            }
        }
    });

    let cleanup_state = state.clone();
    let cleanup_ids = channel_ids;
    let cleanup_system = [access_token_channel, system_channel];
    let cleanup_terminated = terminated.clone();
    tokio::spawn(async move {
        tokio::select! {
            _ = tx.closed() => {}
            _ = wait_for_termination(cleanup_terminated) => {}
        }
        heartbeat.abort();
        if let Some(subscription_heartbeat) = subscription_heartbeat {
            subscription_heartbeat.abort();
        }

        for channel_id in &cleanup_ids {
            let action = cleanup_state
                .redis
                .registry()
                .lock()
                .await
                .unsubscribe(channel_id, listener_id);
            cleanup_state.redis.apply(action);
        }

        cleanup_state
            .metrics
            .connected_clients
            .with_label_values(&["eventsource"])
            .dec();
        for channel_id in &cleanup_system {
            let action = cleanup_state
                .redis
                .registry()
                .lock()
                .await
                .unsubscribe(channel_id, system_listener_id);
            cleanup_state.redis.apply(action);
        }

        cleanup_state
            .metrics
            .connected_channels
            .with_label_values(&["eventsource", "system"])
            .sub(2);

        cleanup_state
            .metrics
            .connected_channels
            .with_label_values(&["eventsource", channel.as_str()])
            .dec();
    });

    let stream = {
        use futures_util::StreamExt as _;
        tokio_stream::wrappers::ReceiverStream::new(rx).take_until(wait_for_termination(terminated))
    };

    let mut response = Response::new(Body::from_stream(stream));
    for (name, value) in SSE_HEADERS {
        response.headers_mut().insert(
            header::HeaderName::from_static(match name {
                "Content-Type" => "content-type",
                "Cache-Control" => "cache-control",
                _ => "transfer-encoding",
            }),
            HeaderValue::from_static(value),
        );
    }
    response
}

async fn unknown_channel() -> Response {
    error_response(&StreamingError::Request(
        "Unknown channel requested".to_owned(),
    ))
}

async fn upgrade_websocket(
    state: AppState,
    request_id: RequestId,
    query: Value,
    uri: axum::http::Uri,
    headers: HeaderMap,
    mut upgrade: WebSocketUpgrade,
    guard: Option<StreamGuard>,
) -> Response {
    tracing::info!(
        request_id = %request_id.0,
        url = %sanitize_request_url(&uri.to_string()),
        headers = ?crate::logging::redacted_headers(
            headers
                .iter()
                .filter_map(|(name, value)| Some((name.as_str(), value.to_str().ok()?)))
        ),
        "Streaming WebSocket request"
    );

    let account = match authenticate(&state, &headers, &query).await {
        Ok(account) => account,
        Err(err) => {
            let (status_code, message) = extract_status_and_message(Some(&err));
            let mut response = StatusCode::from_u16(status_code)
                .unwrap_or(StatusCode::INTERNAL_SERVER_ERROR)
                .into_response();
            response
                .headers_mut()
                .insert(header::CONNECTION, HeaderValue::from_static("close"));
            response
                .headers_mut()
                .insert(header::CONTENT_TYPE, HeaderValue::from_static("text/plain"));
            response
                .headers_mut()
                .insert(header::CONTENT_LENGTH, HeaderValue::from_static("0"));
            if let Ok(message) = HeaderValue::from_str(&message) {
                response.headers_mut().insert("x-error-message", message);
            }
            return response;
        }
    };

    let protocol = upgrade.requested_protocols().next().cloned();
    if let Some(protocol) = protocol {
        upgrade.set_selected_protocol(protocol);
    }

    let account_id = account.account_id.clone();
    upgrade
        .max_message_size(WS_MAX_PAYLOAD_BYTES)
        .max_frame_size(WS_MAX_PAYLOAD_BYTES)
        .on_upgrade(move |socket| {
            async move {
                let _guard = guard;
                handle_socket(socket, state, account, query).await;
            }
            .instrument(tracing::info_span!(
                "websocket",
                request_id = %request_id.0,
                account_id = %account_id,
            ))
        })
}

async fn handle_socket(socket: WebSocket, state: AppState, account: ResolvedAccount, query: Value) {
    use futures_util::{SinkExt, StreamExt};

    state
        .metrics
        .connected_clients
        .with_label_values(&["websocket"])
        .inc();

    let (mut sink, mut stream) = socket.split();
    let (tx, mut rx, terminated) = outbound_channel::<Message>(OUTBOUND_QUEUE_CAPACITY);

    let writer_termination = tx.termination.clone();
    let writer = tokio::spawn(async move {
        while let Some(message) = rx.recv().await {
            let closing = matches!(message, Message::Close(_));
            if sink.send(message).await.is_err() {
                break;
            }
            if closing {
                break;
            }
        }
        writer_termination.send_replace(true);
    });

    let subscriptions = Arc::new(Mutex::new(SessionSubscriptions::default()));
    let filter_cache = FilterCache::default();

    let system_listener_id = state.next_listener_id();
    let access_token_channel = format!("timeline:access_token:{}", account.access_token_id);
    let system_channel = format!("timeline:system:{}", account.account_id);

    {
        let terminator = tx.termination.clone();
        let system_filter_cache = filter_cache.clone();
        let listener: crate::subscriptions::Listener =
            Arc::new(
                move |value: &Value| match value.get("event").and_then(Value::as_str) {
                    Some("kill") => {
                        terminator.send_replace(true);
                    }
                    Some("filters_changed") => invalidate_filter_cache(&system_filter_cache),
                    _ => {}
                },
            );

        for channel in [&access_token_channel, &system_channel] {
            let action = state.redis.registry().lock().await.subscribe(
                channel,
                system_listener_id,
                Arc::clone(&listener),
            );
            state.redis.apply(action);
        }

        subscriptions.lock().await.insert_system(
            access_token_channel,
            system_channel,
            system_listener_id,
        );

        state
            .metrics
            .connected_channels
            .with_label_values(&["websocket", "system"])
            .add(2);
    }

    let initial_stream = query
        .get("stream")
        .and_then(crate::utils::first_param)
        .filter(|stream| !stream.is_empty());

    let termination = wait_for_termination(terminated);
    tokio::pin!(termination);
    let terminated = if let Some(stream_name) = initial_stream {
        subscribe_channel(
            &state,
            &subscriptions,
            &tx,
            &account,
            Channel::parse(&stream_name),
            &crate::session::stream_params_from(&query),
            &filter_cache,
        )
        .await
    } else {
        false
    };

    let pinger_tx = tx.clone();
    let keep_alive = Arc::new(std::sync::Mutex::new(KeepAlive::default()));
    let sweep_state = Arc::clone(&keep_alive);
    let next_ping = state.next_ping_at();
    let pinger = tokio::spawn(async move {
        let mut interval =
            tokio::time::interval_at(next_ping, Duration::from_millis(WS_PING_INTERVAL_MS));
        loop {
            interval.tick().await;

            let decision = match sweep_state.lock() {
                Ok(mut keep_alive) => keep_alive.sweep(),
                Err(_) => break,
            };

            match decision {
                SweepDecision::Terminate => {
                    pinger_tx.terminate();
                    break;
                }
                SweepDecision::Ping => {
                    if !pinger_tx.enqueue(Message::Ping(Vec::new().into())) {
                        break;
                    }
                }
            }
        }
    });

    let terminated = if terminated {
        true
    } else {
        loop {
            let message = tokio::select! {
                _ = &mut termination => break true,
                message = stream.next() => message,
            };
            let Some(Ok(message)) = message else {
                break false;
            };

            match message {
                Message::Pong(_) => {
                    if let Ok(mut keep_alive) = keep_alive.lock() {
                        keep_alive.on_pong();
                    }
                }
                Message::Binary(_) => {
                    tracing::warn!("Received binary data, closing connection");
                    tx.enqueue(Message::Close(Some(CloseFrame {
                        code: WS_UNSUPPORTED_DATA,
                        reason: WS_BINARY_MESSAGE_REASON.into(),
                    })));
                    break false;
                }
                Message::Text(text) => {
                    let Some(action) = parse_client_message(&text) else {
                        continue;
                    };

                    match action {
                        ClientAction::Subscribe { stream, params } => {
                            if subscribe_channel(
                                &state,
                                &subscriptions,
                                &tx,
                                &account,
                                Channel::parse(&stream),
                                &params,
                                &filter_cache,
                            )
                            .await
                            {
                                break true;
                            }
                        }
                        ClientAction::Unsubscribe { stream, params } => {
                            if unsubscribe_channel(
                                &state,
                                &subscriptions,
                                &tx,
                                &account,
                                Channel::parse(&stream),
                                &params,
                            )
                            .await
                            {
                                break true;
                            }
                        }
                        ClientAction::Unknown => {}
                    }
                }
                Message::Close(_) => break false,
                Message::Ping(_) => {}
            }
        }
    };

    pinger.abort();
    drop(stream);
    if terminated || tx.is_terminated() {
        writer.abort();
    }
    let keys = subscriptions.lock().await.keys();
    for key in keys {
        let channel_ids = crate::session::channel_ids_from_key(&key);
        if let Some(subscription) = subscriptions.lock().await.remove(&channel_ids) {
            subscription.stop_heartbeat();

            for channel_id in &channel_ids {
                let action = state
                    .redis
                    .registry()
                    .lock()
                    .await
                    .unsubscribe(channel_id, subscription.listener);
                state.redis.apply(action);
            }

            state
                .metrics
                .connected_channels
                .with_label_values(&["websocket", subscription.channel.as_str()])
                .dec();
        }
    }

    state
        .metrics
        .connected_clients
        .with_label_values(&["websocket"])
        .dec();

    if !terminated && !tx.enqueue(Message::Close(None)) {
        writer.abort();
    }
    let _ = writer.await;
}

async fn subscribe_channel(
    state: &AppState,
    subscriptions: &Arc<Mutex<SessionSubscriptions>>,
    tx: &Outbound<Message>,
    account: &ResolvedAccount,
    channel: Option<Channel>,
    params: &StreamParams,
    filter_cache: &FilterCache,
) -> bool {
    let resolved = match tokio::select! {
        _ = wait_for_termination(tx.termination_receiver()) => return true,
        resolved = resolve(state, account, channel, params) => resolved,
    } {
        Ok(resolved) => resolved,
        Err(err) => {
            let (status_code, message) = extract_status_and_message(Some(&err));
            tracing::error!(error = %message, "Websocket subscription error");
            tx.enqueue(Message::Text(ws_error(&message, status_code).into()));
            return tx.is_terminated();
        }
    };

    let SubscribeOutcome::Subscribed(key) = subscriptions
        .lock()
        .await
        .begin_subscribe(&resolved.channel_ids)
    else {
        return tx.is_terminated();
    };

    let stream_name = crate::channels::stream_name(resolved.channel, params);
    let listener_id = state.next_listener_id();
    let sender = tx.clone();
    let sent = state
        .metrics
        .messages_sent
        .with_label_values(&["websocket"]);

    let transmit: Transmit = Arc::new(move |event: &str, payload: &str| {
        sent.inc();
        sender.enqueue(Message::Text(
            ws_message(&stream_name, event, payload).into(),
        ));
    });

    let listener = build_listener_with_cache(
        state.pool.clone(),
        Viewer {
            account_id: account.account_id.parse().ok(),
            chosen_languages: account.chosen_languages.clone(),
        },
        resolved.options,
        transmit,
        filter_cache.clone(),
    );

    for channel_id in &resolved.channel_ids {
        let action = state.redis.registry().lock().await.subscribe(
            channel_id,
            listener_id,
            Arc::clone(&listener),
        );
        state.redis.apply(action);
    }

    state
        .metrics
        .connected_channels
        .with_label_values(&["websocket", resolved.channel.as_str()])
        .inc();

    let heartbeat = state.start_heartbeat(resolved.channel_ids.clone());

    subscriptions.lock().await.insert(
        key,
        Subscription {
            channel: resolved.channel,
            listener: listener_id,
            heartbeat,
        },
    );

    tx.is_terminated()
}

async fn unsubscribe_channel(
    state: &AppState,
    subscriptions: &Arc<Mutex<SessionSubscriptions>>,
    tx: &Outbound<Message>,
    account: &ResolvedAccount,
    channel: Option<Channel>,
    params: &StreamParams,
) -> bool {
    let resolved = match tokio::select! {
        _ = wait_for_termination(tx.termination_receiver()) => return true,
        resolved = resolve(state, account, channel, params) => resolved,
    } {
        Ok(resolved) => resolved,
        Err(err) => {
            tracing::error!(error = %err, "Websocket unsubscribe error");
            tx.enqueue(Message::Text(ws_unsubscribe_error().into()));
            return tx.is_terminated();
        }
    };

    let Some(subscription) = subscriptions.lock().await.remove(&resolved.channel_ids) else {
        return tx.is_terminated();
    };

    subscription.stop_heartbeat();

    for channel_id in &resolved.channel_ids {
        let action = state
            .redis
            .registry()
            .lock()
            .await
            .unsubscribe(channel_id, subscription.listener);
        state.redis.apply(action);
    }

    state
        .metrics
        .connected_channels
        .with_label_values(&["websocket", subscription.channel.as_str()])
        .dec();

    tx.is_terminated()
}

async fn resolve(
    state: &AppState,
    account: &ResolvedAccount,
    channel: Option<Channel>,
    params: &StreamParams,
) -> Result<crate::channels::ResolvedChannel, StreamingError> {
    check_scopes(&account.scopes, channel)?;

    let backend = crate::backend::PostgresBackend::new(&state.pool);

    crate::channels::channel_name_to_ids(
        &backend,
        &account.account_id,
        &account.scopes,
        account.permissions,
        channel,
        params,
    )
    .await
}

#[cfg(test)]
mod outbound_tests {
    use super::*;

    #[test]
    fn full_queue_terminates_and_control_bypasses_capacity() {
        let (outbound, _receiver, terminated) = outbound_channel::<u8>(1);
        assert!(outbound.enqueue(1));
        assert!(!outbound.enqueue(2));
        assert!(*terminated.borrow());

        let (outbound, _receiver, terminated) = outbound_channel::<u8>(1);
        assert!(outbound.enqueue(1));
        outbound.terminate();
        assert!(*terminated.borrow());
    }
}
