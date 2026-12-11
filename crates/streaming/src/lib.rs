pub mod app;
pub mod backend;
pub mod channels;
pub mod database;
pub mod env;
pub mod errors;
pub mod filters;
pub mod logging;
pub mod metrics;
pub mod proxy;
pub mod queries;
pub mod redis;
pub mod redis_runtime;
pub mod server;
pub mod session;
pub mod stream_from;
pub mod subscriptions;
pub mod utils;

use std::future::Future;
use std::sync::Arc;

use tokio::sync::Mutex;

use crate::{
    app::AppState,
    database::Database,
    env::Env,
    metrics::StreamingMetrics,
    redis as redis_config,
    server::{bind_target, BindTarget},
    subscriptions::SubscriptionRegistry,
};

/// Streaming's state over a database pool the server opened: its Redis subscription, metrics and
/// proxy settings. The environment, its `.env` files and logging are the server's as well.
pub async fn prepare(
    env: &Env,
    pool: sqlx::PgPool,
) -> Result<AppState, Box<dyn std::error::Error>> {
    // Deviation: Fastodon has no development environment. Upstream defaults `NODE_ENV` to
    // `development`; the port defaults it to `production` and refuses any other value.
    let environment = env.falsy_or("NODE_ENV", "production");
    if environment != "production" {
        return Err(format!(
            "NODE_ENV is {environment:?}, but Fastodon's streaming server runs only as \"production\"."
        )
        .into());
    }

    let redis_configuration = redis_config::config_from_env(env)?;
    let redis = redis_config::create_client(&redis_configuration).await?;

    let registry = Arc::new(Mutex::new(SubscriptionRegistry::new(None)));
    let subscriber = redis_runtime::RedisSubscriber::spawn(&redis, registry).await?;

    let metrics = StreamingMetrics::new()?;
    let trusted_proxies = proxy::trusted_proxies(env)?;
    tracing::debug!(?trusted_proxies, "Trusted proxy configuration");

    Ok(AppState::new(
        Database::new(pool),
        metrics,
        subscriber,
        redis,
        trusted_proxies,
    ))
}

/// Streaming on its own port (`BIND` and `PORT`, 4000 by default) or socket (`SOCKET`), until
/// `shutdown` resolves.
pub async fn serve(
    env: &Env,
    state: AppState,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> Result<(), Box<dyn std::error::Error>> {
    let app = app::router(state);

    match bind_target(env)? {
        #[cfg(not(unix))]
        BindTarget::UnixSocket(_) => {
            return Err("Unix sockets are not supported on this platform".into());
        }
        #[cfg(unix)]
        BindTarget::UnixSocket(path) => {
            let (listener, _socket_guard) = server::bind_unix_socket(&path).await?;

            tracing::info!("Streaming API now listening on {path}");
            axum::serve(listener, app)
                .with_graceful_shutdown(shutdown)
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
            .with_graceful_shutdown(shutdown)
            .await?;
        }
    }

    Ok(())
}
