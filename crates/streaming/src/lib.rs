pub mod app;
pub mod backend;
pub mod channels;
pub mod database;
pub mod dotenv;
pub mod env;
pub mod errors;
pub mod filters;
pub mod logging;
pub mod metrics;
pub mod pg_connection_string;
pub mod proxy;
pub mod queries;
pub mod redis;
pub mod redis_runtime;
pub mod server;
pub mod session;
pub mod stream_from;
pub mod subscriptions;
pub mod utils;

use std::sync::Arc;

use tokio::sync::Mutex;

use crate::{
    app::{router, AppState},
    env::Env,
    logging::{resolve_log_level, LogLevel},
    metrics::StreamingMetrics,
    redis as redis_config,
    server::{bind_target, BindTarget},
    subscriptions::SubscriptionRegistry,
};

pub async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut env = Env::from_process();

    // Deviation: Fastodon has no development environment. Upstream defaults `NODE_ENV` to
    // `development`; the port defaults it to `production` and refuses any other value.
    let environment = env.falsy_or("NODE_ENV", "production").to_string();
    if environment != "production" {
        return Err(format!(
            "NODE_ENV is {environment:?}, but Fastodon's streaming server runs only as \"production\"."
        )
        .into());
    }

    let current_dir = std::env::current_dir()?;
    let streaming_dir = dotenv::streaming_dir(&env, &current_dir);
    let dotenv_path = dotenv::dotenv_path(&streaming_dir);
    let loaded = dotenv::load(&mut env, &dotenv_path);

    let level = resolve_log_level(&env);
    tracing_subscriber::fmt()
        .json()
        .with_max_level(match level {
            LogLevel::Trace => tracing::Level::TRACE,
            LogLevel::Debug => tracing::Level::DEBUG,
            LogLevel::Info => tracing::Level::INFO,
            LogLevel::Warn => tracing::Level::WARN,
            LogLevel::Error | LogLevel::Fatal => tracing::Level::ERROR,
        })
        .init();

    if loaded {
        tracing::debug!(path = %dotenv_path.display(), "Loaded environment file");
    }

    let db = database::config_from_env(&env)?;
    let pool = database::create_pool_with_env(&db, &env)?;

    let redis_configuration = redis_config::config_from_env(&env)?;
    let redis = redis_config::create_client(&redis_configuration).await?;

    let registry = Arc::new(Mutex::new(SubscriptionRegistry::new(None)));
    let subscriber = redis_runtime::RedisSubscriber::spawn(&redis, registry).await?;

    let metrics = StreamingMetrics::new()?;
    let trusted_proxies = proxy::trusted_proxies(&env)?;
    tracing::debug!(?trusted_proxies, "Trusted proxy configuration");

    let state = AppState::new(pool, metrics, subscriber, redis.clone(), trusted_proxies);
    let app = router(state);

    match bind_target(&env)? {
        #[cfg(not(unix))]
        BindTarget::UnixSocket(_) => {
            return Err("Unix sockets are not supported on this platform".into());
        }
        #[cfg(unix)]
        BindTarget::UnixSocket(path) => {
            let (listener, _socket_guard) = server::bind_unix_socket(&path).await?;

            tracing::info!("Streaming API now listening on {path}");
            axum::serve(listener, app)
                .with_graceful_shutdown(shutdown_signal())
                .await?;
        }
        BindTarget::Tcp { bind, port } => {
            let listener = if bind.is_empty() {
                match tokio::net::TcpListener::bind(("::", port)).await {
                    Ok(listener) => listener,
                    Err(_) => tokio::net::TcpListener::bind(("0.0.0.0", port)).await?,
                }
            } else {
                tokio::net::TcpListener::bind((bind.as_str(), port)).await?
            };
            let address = listener.local_addr()?;

            tracing::info!("Streaming API now listening on {address}");
            axum::serve(
                listener,
                app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
            )
            .with_graceful_shutdown(shutdown_signal())
            .await?;
        }
    }

    Ok(())
}

async fn shutdown_signal() {
    let interrupt = async {
        tokio::signal::ctrl_c().await.ok();
    };

    #[cfg(unix)]
    let terminate = async {
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("SIGTERM handler installs")
            .recv()
            .await;
    };
    #[cfg(windows)]
    let terminate = async {
        let mut close = tokio::signal::windows::ctrl_close().expect("close handler installs");
        let mut shutdown =
            tokio::signal::windows::ctrl_shutdown().expect("shutdown handler installs");
        tokio::select! {
            _ = close.recv() => {}
            _ = shutdown.recv() => {}
        }
    };

    tokio::select! {
        _ = interrupt => {}
        _ = terminate => {}
    }

    tracing::info!("Shutting down");
}
