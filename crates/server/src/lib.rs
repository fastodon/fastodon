#![recursion_limit = "256"]

pub mod app;
pub mod config;
pub mod db;
pub mod server;
#[path = "lib/mod.rs"]
pub mod support;
pub mod vendor;

pub use app::models;
pub use app::policies;
pub use app::validators;

pub use app::controllers::api::base_controller as auth;
pub use app::controllers::concerns::api::error_handling as error;

use axum::body::{Body, BodyDataStream, Bytes};
use axum::Router;
use futures_util::Stream;
use sqlx::PgPool;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

#[derive(Clone)]
pub struct AppState(Arc<AppStateData>);

pub struct AppStateData {
    pub database: app::helpers::database_helper::Database,
    pub redis: redis::aio::ConnectionManager,
    pub worker_redis: redis::aio::ConnectionManager,
    pub env: config::Env,
    pub request: app::lib::request::Environment,
    pub runtime: std::sync::Arc<app::services::activitypub_context::Runtime>,
    pub vite: ViteRuntime,
    pub web: app::views::page::WebRuntime,
}

pub struct ViteRuntime {
    pub config: vendor::vite_ruby::Config,
    pub manifest: vendor::vite_ruby::Manifest,
}

#[derive(Clone)]
struct WebRequestRuntime {
    permits: Arc<tokio::sync::Semaphore>,
}

struct ResponseLifetime {
    body: BodyDataStream,
    permit: Option<tokio::sync::OwnedSemaphorePermit>,
    request: Option<config::proxy_protocol::RequestActivity>,
    stream: Option<Arc<config::proxy_protocol::RequestActivity>>,
}

#[cfg(unix)]
#[derive(Debug)]
struct UnixSocketGuard {
    device: u64,
    inode: u64,
    path: std::path::PathBuf,
}

impl WebRequestRuntime {
    fn new(concurrency: usize) -> std::io::Result<Self> {
        if concurrency > tokio::sync::Semaphore::MAX_PERMITS {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "aggregate web concurrency is too large",
            ));
        }
        Ok(Self {
            permits: Arc::new(tokio::sync::Semaphore::new(concurrency)),
        })
    }
}

impl ResponseLifetime {
    fn new(
        body: Body,
        permit: tokio::sync::OwnedSemaphorePermit,
        request: Option<config::proxy_protocol::RequestActivity>,
    ) -> Self {
        Self {
            body: body.into_data_stream(),
            permit: Some(permit),
            request,
            stream: None,
        }
    }

    fn finish(&mut self) {
        self.request.take();
        self.permit.take();
        self.stream.take();
    }
}

impl Stream for ResponseLifetime {
    type Item = Result<Bytes, axum::Error>;

    fn poll_next(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let result = Pin::new(&mut self.body).poll_next(context);
        if matches!(&result, Poll::Ready(None) | Poll::Ready(Some(Err(_)))) {
            self.finish();
        }
        result
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.body.size_hint()
    }
}

impl Drop for ResponseLifetime {
    fn drop(&mut self) {
        self.finish();
    }
}

#[cfg(unix)]
impl UnixSocketGuard {
    fn new(path: std::path::PathBuf, metadata: &std::fs::Metadata) -> Self {
        use std::os::unix::fs::MetadataExt;

        Self {
            device: metadata.dev(),
            inode: metadata.ino(),
            path,
        }
    }
}

#[cfg(unix)]
impl Drop for UnixSocketGuard {
    fn drop(&mut self) {
        use std::os::unix::fs::{FileTypeExt, MetadataExt};

        let Ok(metadata) = std::fs::symlink_metadata(&self.path) else {
            return;
        };
        if metadata.file_type().is_socket()
            && metadata.dev() == self.device
            && metadata.ino() == self.inode
        {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

impl AppState {
    pub fn new(data: AppStateData) -> Self {
        Self(Arc::new(data))
    }

    pub fn writing(&self) -> &PgPool {
        self.database.writing()
    }

    pub fn reading(&self) -> &PgPool {
        self.database.reading()
    }

    pub fn rails_env(&self) -> config::RailsEnv {
        config::RailsEnv::from_env(&self.env)
    }

    pub fn hosts(&self) -> config::Hosts {
        config::Hosts::resolve(&self.env, self.rails_env())
    }

    pub async fn authorized_fetch_mode(&self) -> error::AppResult<bool> {
        let mut redis = self.redis.clone();
        self.runtime
            .authorized_fetch_mode(self.reading(), &mut redis)
            .await
    }

    pub async fn authorized_fetch(
        &self,
    ) -> error::AppResult<app::helpers::authorized_fetch_helper::Mode> {
        let mut redis = self.redis.clone();
        self.runtime
            .authorized_fetch(self.reading(), &mut redis)
            .await
    }

    pub async fn actors_require_signature(&self) -> error::AppResult<bool> {
        let mut redis = self.redis.clone();
        self.runtime
            .actors_require_signature(self.reading(), &mut redis)
            .await
    }
}

impl std::ops::Deref for AppState {
    type Target = AppStateData;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

/// The web server, ready to listen.
pub struct Web {
    state: AppState,
    bind: config::puma::Bind,
    proxy_protocol_v1: bool,
    persistent_timeout: std::time::Duration,
    request_concurrency: usize,
    web_request_runtime: WebRequestRuntime,
}

/// Opens the web server's database pool, Redis and assets. `env` is already prepared (see
/// `server::start`).
pub async fn prepare_web(
    env: config::Env,
    rails_env: config::RailsEnv,
) -> Result<Web, Box<dyn std::error::Error>> {
    // Deviation: PAM sign-in is not ported, so the setting does nothing.
    if config::env::is_true(&env, "PAM_ENABLED") {
        tracing::warn!(
            "PAM_ENABLED is set, but PAM sign-in is not supported: PAM users cannot sign in"
        );
    }
    let bind = config::puma::bind(&env)?;
    let proxy_protocol_v1 = config::puma::proxy_protocol_v1(&env);
    let persistent_timeout = config::puma::persistent_timeout(&env);
    let request_concurrency = config::puma::aggregate_request_concurrency(&env)?;
    let web_request_runtime = WebRequestRuntime::new(request_concurrency)?;
    let request = app::lib::request::Environment::resolve(&env, rails_env)?;
    let runtime = std::sync::Arc::new(app::services::activitypub_context::Runtime::resolve(
        &env,
        rails_env,
        request.clone(),
    ));
    let database = app::helpers::database_helper::Database::connect(&env, rails_env, false).await?;
    let rails_root = config::paths::rails_root(&env);
    let vite_config =
        vendor::vite_ruby::Config::resolve(&env, rails_env, &rails_root.to_string_lossy());
    // Deviation: Mastodon's `Vite::Manifest` loads on the first lookup and, with `auto_build` on
    // (the test environment), builds there when a manifest file is missing. The port loads it at
    // boot, so that build runs at boot too.
    let manifest = vite_config.load_manifest_or_build().await;
    let vite = ViteRuntime {
        manifest,
        config: vite_config,
    };
    let mut web = app::views::page::WebRuntime::try_resolve(&rails_root)?;
    web.discovered_sso_host = config::content_security_policy::discover_sso_host(
        &app::lib::content_security_policy::Config::from_env(
            &env,
            &config::Hosts::resolve(&env, rails_env),
            rails_env,
        ),
    )
    .await;
    let state = AppState::new(AppStateData {
        database,
        redis: config::redis::connect().await?,
        worker_redis: config::redis::connect_sidekiq().await?,
        env,
        request,
        runtime,
        vite,
        web,
    });

    Ok(Web {
        state,
        bind,
        proxy_protocol_v1,
        persistent_timeout,
        request_concurrency,
        web_request_runtime,
    })
}

/// Serves the web server until `stop` resolves. `streaming`, when given, answers
/// `/api/v1/streaming` on the same port, outside the web server's request limit: its connections
/// stay open for as long as a client listens.
pub async fn serve_web(
    web: Web,
    streaming: Option<Router>,
    stop: impl std::future::Future<Output = ()> + Send + 'static,
) -> Result<(), Box<dyn std::error::Error>> {
    let Web {
        state,
        bind,
        proxy_protocol_v1,
        persistent_timeout,
        request_concurrency,
        web_request_runtime,
    } = web;
    let app = router(state).layer(axum::middleware::from_fn_with_state(
        web_request_runtime,
        web_request,
    ));
    let app = with_streaming(app, streaming)
        .into_make_service_with_connect_info::<config::proxy_protocol::ConnectionInfo>();

    match bind {
        #[cfg(not(unix))]
        config::puma::Bind::Unix(_) => Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "Unix sockets are not supported on this platform",
        )
        .into()),
        #[cfg(unix)]
        config::puma::Bind::Unix(options) => {
            let (listener, _socket_guard) = bind_unix_socket(&options).await?;
            let listener = config::proxy_protocol::ProxyProtocolUnixListener::new(
                listener,
                proxy_protocol_v1,
                persistent_timeout,
                request_concurrency,
            );
            tracing::info!(socket = %options.path, "mastodon listening");
            axum::serve(listener, app)
                .with_graceful_shutdown(stop)
                .await?;
            Ok(())
        }
        config::puma::Bind::Tcp(addr) => {
            let listeners = bind_tcp(&addr).await?;
            let listener = config::proxy_protocol::ProxyProtocolTcpListener::from_listeners(
                listeners,
                proxy_protocol_v1,
                persistent_timeout,
                request_concurrency,
            );
            tracing::info!(%addr, "mastodon listening");
            axum::serve(listener, app)
                .with_graceful_shutdown(stop)
                .await?;
            Ok(())
        }
    }
}

/// `app`, with the streaming API's paths going to `streaming` instead.
fn with_streaming(app: Router, streaming: Option<Router>) -> Router {
    let Some(streaming) = streaming else {
        return app;
    };
    // As a plain service: `route_service` refuses a `Router`, and `nest` would strip the path the
    // streaming routes match on.
    let streaming = streaming
        .layer(axum::middleware::from_fn(streaming_request))
        .into_service::<Body>();
    Router::new()
        .route_service("/api/v1/streaming", streaming.clone())
        // The web app's WebSocket path: `{*path}` doesn't match an empty tail.
        .route_service("/api/v1/streaming/", streaming.clone())
        .route_service("/api/v1/streaming/{*path}", streaming)
        .fallback_service(app)
}

/// Streaming on the web port: the address it logs, and the connection kept open while a stream
/// lasts, which the web listener would otherwise close as idle.
async fn streaming_request(
    mut request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let connection = request
        .extensions()
        .get::<axum::extract::ConnectInfo<config::proxy_protocol::ConnectionInfo>>()
        .map(|info| info.0.clone());
    let Some(connection) = connection else {
        return next.run(request).await;
    };
    request
        .extensions_mut()
        .insert(axum::extract::ConnectInfo(connection.address()));
    // A WebSocket keeps its clone until it closes; an event stream, until its body ends.
    let activity = Arc::new(connection.begin_request());
    request
        .extensions_mut()
        .insert(mastodon_streaming::app::StreamGuard(activity.clone()));
    let response = next.run(request).await;
    let (parts, body) = response.into_parts();
    axum::response::Response::from_parts(
        parts,
        Body::from_stream(ResponseLifetime {
            body: body.into_data_stream(),
            permit: None,
            request: None,
            stream: Some(activity),
        }),
    )
}

async fn web_request(
    axum::extract::State(runtime): axum::extract::State<WebRequestRuntime>,
    mut request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let connection = request
        .extensions()
        .get::<axum::extract::ConnectInfo<config::proxy_protocol::ConnectionInfo>>()
        .map(|info| info.0.clone());
    let request_activity = connection.as_ref().map(|info| info.begin_request());
    if let Some(info) = connection {
        request
            .extensions_mut()
            .insert(axum::extract::ConnectInfo(info.address()));
    }
    let permit = runtime
        .permits
        .acquire_owned()
        .await
        .expect("web request semaphore remains open");
    let response = next.run(request).await;
    let (parts, body) = response.into_parts();
    axum::response::Response::from_parts(
        parts,
        Body::from_stream(ResponseLifetime::new(body, permit, request_activity)),
    )
}

async fn bind_tcp(address: &str) -> std::io::Result<Vec<tokio::net::TcpListener>> {
    let mut addresses = tokio::net::lookup_host(address).await?.collect::<Vec<_>>();
    addresses.dedup();
    if addresses.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AddrNotAvailable,
            format!("no address resolved for {address}"),
        ));
    }

    if address.starts_with("localhost:") {
        return addresses.into_iter().map(bind_tcp_address).collect();
    }

    let mut error = None;
    for address in addresses {
        match bind_tcp_address(address) {
            Ok(listener) => return Ok(vec![listener]),
            Err(bind_error) => error = Some(bind_error),
        }
    }
    Err(error.expect("a resolved TCP address was attempted"))
}

fn bind_tcp_address(address: std::net::SocketAddr) -> std::io::Result<tokio::net::TcpListener> {
    let domain = if address.is_ipv6() {
        socket2::Domain::IPV6
    } else {
        socket2::Domain::IPV4
    };
    let socket = socket2::Socket::new(domain, socket2::Type::STREAM, Some(socket2::Protocol::TCP))?;
    socket.set_reuse_address(true)?;
    socket.set_nonblocking(true)?;
    socket.bind(&address.into())?;
    socket.listen(config::puma::DEFAULT_BACKLOG)?;
    let listener: std::net::TcpListener = socket.into();
    tokio::net::TcpListener::from_std(listener)
}

#[cfg(unix)]
async fn bind_unix_socket(
    options: &config::puma::UnixBind,
) -> std::io::Result<(tokio::net::UnixListener, Option<UnixSocketGuard>)> {
    use std::os::unix::fs::PermissionsExt;

    let path = options.path.as_str();
    if path.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "Unix socket path is empty",
        ));
    }
    if let Some(name) = path.strip_prefix('@') {
        #[cfg(any(target_os = "linux", target_os = "android"))]
        {
            use std::os::unix::ffi::OsStringExt;

            let mut bytes = Vec::with_capacity(name.len() + 1);
            bytes.push(0);
            bytes.extend_from_slice(name.as_bytes());
            let address = std::path::PathBuf::from(std::ffi::OsString::from_vec(bytes));
            return Ok((bind_unix_address(&address, options.backlog)?, None));
        }
        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        {
            let _ = name;
            return Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "abstract Unix sockets are unsupported on this operating system",
            ));
        }
    }

    prepare_unix_socket(path).await?;
    let listener = bind_unix_address(std::path::Path::new(path), options.backlog)?;
    let metadata = std::fs::symlink_metadata(path)?;
    let guard = UnixSocketGuard::new(std::path::PathBuf::from(path), &metadata);
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(options.mode))?;
    Ok((listener, Some(guard)))
}

#[cfg(unix)]
fn bind_unix_address(
    path: &std::path::Path,
    backlog: i32,
) -> std::io::Result<tokio::net::UnixListener> {
    let socket = socket2::Socket::new(socket2::Domain::UNIX, socket2::Type::STREAM, None)?;
    socket.set_nonblocking(true)?;
    socket.bind(&socket2::SockAddr::unix(path)?)?;
    socket.listen(backlog)?;
    let listener: std::os::unix::net::UnixListener = socket.into();
    tokio::net::UnixListener::from_std(listener)
}

#[cfg(unix)]
async fn prepare_unix_socket(path: &str) -> std::io::Result<()> {
    use std::os::unix::fs::{FileTypeExt, MetadataExt};

    match std::fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
        Ok(metadata) => {
            if !metadata.file_type().is_socket() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::AddrInUse,
                    format!("the Unix socket path is occupied: {path}"),
                ));
            }
            match tokio::net::UnixStream::connect(path).await {
                Ok(_) => {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::AddrInUse,
                        format!("there is already a server bound to {path}"),
                    ));
                }
                Err(error) if error.kind() == std::io::ErrorKind::ConnectionRefused => {}
                Err(error) => return Err(error),
            }
            let current = std::fs::symlink_metadata(path)?;
            if !current.file_type().is_socket()
                || current.dev() != metadata.dev()
                || current.ino() != metadata.ino()
            {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::AddrInUse,
                    format!("the Unix socket path changed while checking it: {path}"),
                ));
            }
            std::fs::remove_file(path)
        }
    }
}

pub async fn shutdown_signal() {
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

    wait_for_shutdown(interrupt, terminate).await;
    tracing::info!("mastodon shutting down");
}

/// Stop, or the web server's reload signal (SIGUSR1), after which a supervisor restarts it.
pub async fn web_shutdown_signal() {
    let stop = shutdown_signal();
    #[cfg(unix)]
    let reload = async {
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::user_defined1())
            .expect("SIGUSR1 handler installs")
            .recv()
            .await;
    };
    #[cfg(not(unix))]
    let reload = std::future::pending::<()>();

    if wait_for_web_shutdown(stop, reload).await {
        tracing::info!("mastodon web reload requested");
    }
}

async fn wait_for_web_shutdown<S, R>(stop: S, reload: R) -> bool
where
    S: std::future::Future<Output = ()>,
    R: std::future::Future<Output = ()>,
{
    tokio::select! {
        _ = stop => false,
        _ = reload => true,
    }
}

async fn wait_for_shutdown<I, T>(interrupt: I, terminate: T)
where
    I: std::future::Future<Output = ()>,
    T: std::future::Future<Output = ()>,
{
    tokio::select! {
        _ = interrupt => {}
        _ = terminate => {}
    }
}

pub fn router(state: AppState) -> Router {
    let rails_env = state.rails_env();
    let limited_federation_mode = state.runtime.config.limited_federation_mode;

    let html = Router::new()
        .merge(app::controllers::web_app_controllers::routes())
        .merge(app::controllers::oauth::authorized_applications_controller::routes())
        .merge(app::controllers::oauth::disabled_application_routes())
        .merge(app::controllers::oauth::tokens_controller::routes())
        .merge(app::controllers::oauth::authorizations_controller::routes())
        .merge(app::controllers::wrapstodon_controller::routes())
        .merge(app::controllers::accounts_controller::routes())
        .merge(app::controllers::admin::accounts::moderation_actions_controller::routes())
        .merge(app::controllers::admin::account_moderation_notes_controller::routes())
        .merge(app::controllers::admin::accounts_controller::routes())
        .merge(app::controllers::admin::action_logs_controller::routes())
        .merge(app::controllers::admin::announcements_controller::routes())
        .merge(app::controllers::admin::change_emails_controller::routes())
        .merge(app::controllers::admin::confirmations_controller::routes())
        .merge(app::controllers::admin::custom_emojis_controller::routes())
        .merge(app::controllers::admin::dashboard_controller::routes())
        .merge(app::controllers::admin::disputes::appeals_controller::routes())
        .merge(app::controllers::admin::disputes::strikes_controller::routes())
        .merge(app::controllers::admin::domain_allows_controller::routes())
        .merge(app::controllers::admin::domain_blocks_controller::routes())
        .merge(app::controllers::admin::email_domain_blocks_controller::routes())
        .merge(app::controllers::admin::email_subscriptions_controller::routes())
        .merge(app::controllers::admin::email_subscriptions::accounts_controller::routes())
        .merge(app::controllers::admin::email_subscriptions::additional_footer_texts_controller::routes())
        .merge(app::controllers::admin::email_subscriptions::setups_controller::routes())
        .merge(app::controllers::admin::export_domain_allows_controller::routes())
        .merge(app::controllers::admin::export_domain_blocks_controller::routes())
        .merge(app::controllers::admin::fasp::capability_activations_controller::routes())
        .merge(app::controllers::admin::fasp::providers_controller::routes())
        .merge(app::controllers::admin::fasp::registrations_controller::routes())
        .merge(app::controllers::admin::fasp::debug_calls_controller::routes())
        .merge(app::controllers::admin::fasp::debug::callbacks_controller::routes())
        .merge(app::controllers::admin::follow_recommendations_controller::routes())
        .merge(app::controllers::admin::follow_recommendations::suppressions_controller::routes())
        .merge(app::controllers::admin::ignored_server_checks_controller::routes())
        .merge(app::controllers::admin::trends::approvals_controller::routes())
        .merge(app::controllers::admin::instances_controller::routes())
        .merge(app::controllers::admin::instances::moderation_notes_controller::routes())
        .merge(app::controllers::admin::invites_controller::routes())
        .merge(app::controllers::admin::ip_blocks_controller::routes())
        .merge(app::controllers::admin::jobs_controller::routes())
        .merge(app::controllers::admin::moderation_subscriptions_controller::routes())
        .merge(app::controllers::admin::moderation_suggestions_controller::routes())
        .merge(app::controllers::admin::relationships_controller::routes())
        .merge(app::controllers::admin::statuses_controller::routes())
        .merge(app::controllers::admin::collections_controller::routes())
        .merge(app::controllers::admin::relays_controller::routes())
        .merge(app::controllers::admin::report_notes_controller::routes())
        .merge(app::controllers::admin::reports_controller::routes())
        .merge(app::controllers::admin::reports::actions_controller::routes())
        .merge(app::controllers::admin::resets_controller::routes())
        .merge(app::controllers::admin::roles_controller::routes())
        .merge(app::controllers::admin::rules_controller::routes())
        .merge(app::controllers::admin::server_checks_controller::routes())
        .merge(app::controllers::admin::settings_controller::routes())
        .merge(app::controllers::admin::site_uploads_controller::routes())
        .merge(app::controllers::admin::software_updates_controller::routes())
        .merge(app::controllers::admin::tags_controller::routes())
        .merge(app::controllers::admin::terms_of_service_controller::routes())
        .merge(app::controllers::admin::terms_of_service::distributions_controller::routes())
        .merge(app::controllers::admin::terms_of_service::drafts_controller::routes())
        .merge(app::controllers::admin::terms_of_service::generates_controller::routes())
        .merge(app::controllers::admin::terms_of_service::histories_controller::routes())
        .merge(app::controllers::admin::terms_of_service::previews_controller::routes())
        .merge(app::controllers::admin::terms_of_service::tests_controller::routes())
        .merge(app::controllers::admin::trends::links_controller::routes())
        .merge(app::controllers::admin::trends::statuses_controller::routes())
        .merge(app::controllers::admin::trends::tags_controller::routes())
        .merge(app::controllers::admin::trends::links::preview_card_providers_controller::routes())
        .merge(app::controllers::admin::username_blocks_controller::routes())
        .merge(app::controllers::admin::users::roles_controller::routes())
        .merge(app::controllers::admin::users::sign_in_token_authentications_controller::routes())
        .merge(app::controllers::admin::users::two_factor_authentications_controller::routes())
        .merge(app::controllers::admin::warning_presets_controller::routes())
        .merge(app::controllers::admin::webhooks_controller::routes())
        .merge(app::controllers::custom_css_controller::routes())
        .merge(app::controllers::robots_controller::routes())
        .merge(app::controllers::disputes::strikes_controller::routes())
        .merge(app::controllers::disputes::appeals_controller::routes())
        .merge(app::controllers::emojis_controller::routes())
        .merge(app::controllers::filters_controller::routes())
        .merge(app::controllers::filters::statuses_controller::routes())
        .merge(app::controllers::email_subscriptions::confirmations_controller::routes())
        .merge(app::controllers::instance_actors_controller::routes())
        .merge(app::controllers::authorize_interactions_controller::routes())
        .merge(app::controllers::intents_controller::routes())
        .merge(app::controllers::invites_controller::routes())
        .merge(app::controllers::collections_controller::routes())
        .merge(app::controllers::collection_items_controller::routes())
        .merge(app::controllers::follow_accounts_controller::routes())
        .merge(app::controllers::shares_controller::routes())
        .merge(app::controllers::statuses_controller::routes())
        .merge(app::controllers::statuses_cleanup_controller::routes())
        .merge(app::controllers::tags_controller::routes())
        .merge(app::controllers::severed_relationships_controller::routes())
        .merge(app::controllers::unsubscriptions_controller::routes())
        .merge(app::controllers::manifests_controller::routes())
        .merge(app::controllers::media_controller::routes())
        .merge(app::controllers::media_proxy_controller::routes())
        .merge(app::controllers::remote_interaction_helper_controller::routes())
        .merge(app::controllers::relationships_controller::routes())
        .merge(app::controllers::auth::acceptances_controller::routes())
        .merge(app::controllers::auth::challenges_controller::routes())
        .merge(app::controllers::auth::confirmations_controller::routes())
        .merge(app::controllers::auth::omniauth_callbacks_controller::routes())
        .merge(app::controllers::auth::passwords_controller::routes())
        .merge(app::controllers::auth::registrations_controller::routes())
        .merge(app::controllers::auth::sessions::security_key_options_controller::routes())
        .merge(app::controllers::auth::sessions_controller::routes())
        .merge(app::controllers::auth::setup_controller::routes())
        .merge(app::controllers::redirect::accounts_controller::routes())
        .merge(app::controllers::redirect::statuses_controller::routes())
        .merge(app::controllers::redirect::collections_controller::routes())
        .merge(app::controllers::backups_controller::routes())
        .merge(app::controllers::settings::exports::blocked_accounts_controller::routes())
        .merge(app::controllers::settings::exports::blocked_domains_controller::routes())
        .merge(app::controllers::settings::exports::bookmarks_controller::routes())
        .merge(app::controllers::settings::exports::custom_filters_controller::routes())
        .merge(app::controllers::settings::exports::following_accounts_controller::routes())
        .merge(app::controllers::settings::exports::lists_controller::routes())
        .merge(app::controllers::settings::exports::muted_accounts_controller::routes())
        .merge(app::controllers::settings::aliases_controller::routes())
        .merge(app::controllers::settings::applications_controller::routes())
        .merge(app::controllers::settings::deletes_controller::routes())
        .merge(app::controllers::settings::exports_controller::routes())
        .merge(app::controllers::settings::featured_tags_controller::routes())
        .merge(app::controllers::settings::imports_controller::routes())
        .merge(app::controllers::settings::login_activities_controller::routes())
        .merge(app::controllers::settings::preferences::routes())
        .merge(app::controllers::settings::migrations_controller::routes())
        .merge(app::controllers::settings::migration::redirects_controller::routes())
        .merge(app::controllers::settings::pictures_controller::routes())
        .merge(app::controllers::settings::privacy_controller::routes())
        .merge(app::controllers::settings::relay_preferences_controller::routes())
        .merge(app::controllers::settings::profiles_controller::routes())
        .merge(app::controllers::settings::verifications_controller::routes())
        .merge(app::controllers::settings::sessions_controller::routes())
        .merge(app::controllers::settings::two_factor_authentication_methods_controller::routes())
        .merge(app::controllers::settings::two_factor_authentication::confirmations_controller::routes())
        .merge(app::controllers::settings::two_factor_authentication::otp_authentication_controller::routes())
        .merge(app::controllers::settings::two_factor_authentication::recovery_codes_controller::routes())
        .merge(app::controllers::settings::two_factor_authentication::webauthn_credentials_controller::routes())
        .merge(app::controllers::well_known::host_meta_controller::routes())
        .merge(app::controllers::well_known::node_info_controller::routes())
        .merge(app::controllers::well_known::oauth_metadata_controller::routes())
        .merge(app::controllers::well_known::webfinger_controller::routes())
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            app::controllers::concerns::request_forgery_protection::verify,
        ));

    let router = Router::new()
        .merge(app::controllers::health_controller::routes())
        .merge(html)
        .merge(app::controllers::api::routes(
            state.clone(),
            limited_federation_mode,
        ))
        .merge(app::controllers::api::fasp::routes())
        .merge(
            app::controllers::activitypub::routes(limited_federation_mode).layer(
                axum::middleware::from_fn_with_state(
                    state.clone(),
                    app::controllers::api::base_controller::check_self_destruct_layer,
                ),
            ),
        )
        // Rails has no 405: a path whose verb has no route is a routing error like any other, and
        // an action a resource lacks (`ActionNotFound`) is a 404 too.
        .method_not_allowed_fallback(app::controllers::web_app_controllers::fallback)
        .fallback(app::controllers::web_app_controllers::fallback)
        .with_state(state.clone());

    let router = router.layer(axum::middleware::from_fn(
        app::controllers::concerns::localized::wrap_request,
    ));
    let router = router.layer(axum::middleware::from_fn_with_state(
        Arc::new(state.env.clone()),
        app::controllers::concerns::request_target::wrap_request,
    ));
    let router = Router::new().fallback_service(<_ as ::tower::Layer<Router>>::layer(
        &axum::middleware::from_fn(config::route_recognition::strip_optional_format),
        router,
    ));
    let router =
        support::mastodon::middleware::public_file_server::wrap(router, &state.env, rails_env);
    // `config.middleware.use Rack::Deflater if ENV['RACK_COMPRESS'] == 'true'`, ahead of the
    // public file server.
    let router = if config::env::get(&state.env, "RACK_COMPRESS") == Some("true") {
        router.layer(axum::middleware::from_fn(vendor::rack::deflater))
    } else {
        router
    };
    let router = router.layer(axum::middleware::from_fn(vendor::rack::etag));
    let prometheus = support::mastodon::prometheus_exporter::local_server::Runtime::resolve(
        config::prometheus_exporter::Config::resolve(&state.env),
    );
    prometheus.start_process_metrics("puma", state.database.pools());
    let router = support::mastodon::middleware::prometheus_queue_time::wrap(router, prometheus);
    let permissions = config::host_authorization::Permissions::resolve(&state.env, rails_env);
    let router = config::rack_attack::wrap(router, state);
    let router = config::request_id::wrap(router, rails_env);
    let router = Router::new().fallback_service(<_ as ::tower::Layer<Router>>::layer(
        &axum::middleware::from_fn(vendor::rack::method_override),
        router,
    ));
    let router = router.layer(axum::middleware::from_fn(vendor::rack::runtime));
    let router = router.layer(axum::middleware::from_fn(vendor::rack::head));
    let router = config::host_authorization::wrap(router, permissions);
    let router = config::production::wrap(router, rails_env);
    config::cors::wrap(router)
}

#[cfg(test)]
mod web_runtime_tests {
    use super::{
        bind_tcp, bind_unix_socket, prepare_unix_socket, wait_for_shutdown, wait_for_web_shutdown,
        with_streaming, ResponseLifetime, WebRequestRuntime,
    };
    use axum::body::Body;
    use futures_util::StreamExt as _;
    use std::future::{pending, ready};
    use std::os::unix::fs::PermissionsExt;

    fn unix_bind(path: impl Into<String>, mode: u32) -> crate::config::puma::UnixBind {
        crate::config::puma::UnixBind {
            path: path.into(),
            mode,
            backlog: crate::config::puma::DEFAULT_BACKLOG,
        }
    }

    #[tokio::test]
    async fn streaming_paths_go_to_streaming_and_the_rest_to_the_web_app() {
        use tower::ServiceExt as _;

        let answer = |body: &'static str| axum::routing::any(move || async move { body });
        let app = with_streaming(
            axum::Router::new().fallback(answer("web")),
            Some(axum::Router::new().fallback(answer("streaming"))),
        );
        for (path, expected) in [
            ("/api/v1/streaming", "streaming"),
            ("/api/v1/streaming/", "streaming"),
            ("/api/v1/streaming/?stream=user", "streaming"),
            ("/api/v1/streaming/public/local", "streaming"),
            ("/api/v1/streamingx", "web"),
            ("/api/v1/statuses", "web"),
        ] {
            let request = axum::http::Request::get(path).body(Body::empty()).unwrap();
            let response = app.clone().oneshot(request).await.unwrap();
            let body = axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .unwrap();
            assert_eq!(body, expected, "{path}");
        }
    }

    #[tokio::test]
    async fn web_runtime_worker_shutdown_excludes_reload() {
        wait_for_shutdown(ready(()), pending()).await;
        wait_for_shutdown(pending(), ready(())).await;
    }

    #[tokio::test]
    async fn web_runtime_shutdown_distinguishes_reload_from_stop() {
        assert!(!wait_for_web_shutdown(ready(()), pending()).await);
        assert!(wait_for_web_shutdown(pending(), ready(())).await);
    }

    #[tokio::test]
    async fn web_runtime_live_unix_socket_is_not_removed() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("mastodon.sock");
        let listener = tokio::net::UnixListener::bind(&path).unwrap();
        let error = prepare_unix_socket(path.to_str().unwrap())
            .await
            .unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::AddrInUse);
        drop(listener);
        prepare_unix_socket(path.to_str().unwrap()).await.unwrap();
        assert!(!path.exists());
    }

    #[tokio::test]
    async fn web_runtime_pathname_socket_mode_and_cleanup_are_safe() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("mastodon.sock");
        let options = unix_bind(path.to_string_lossy(), 0o600);
        let (listener, guard) = bind_unix_socket(&options).await.unwrap();
        assert_eq!(
            std::fs::symlink_metadata(&path)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        drop(listener);
        drop(guard);
        assert!(!path.exists());

        let options = unix_bind(path.to_string_lossy(), 0o777);
        let (listener, guard) = bind_unix_socket(&options).await.unwrap();
        std::fs::remove_file(&path).unwrap();
        let replacement = tokio::net::UnixListener::bind(&path).unwrap();
        drop(listener);
        drop(guard);
        assert!(path.exists());
        drop(replacement);

        let decoded = directory.path().join("encoded socket");
        let options = unix_bind(decoded.to_string_lossy(), 0o777);
        let (listener, guard) = bind_unix_socket(&options).await.unwrap();
        assert!(decoded.exists());
        drop(listener);
        drop(guard);
        assert!(!decoded.exists());
    }

    #[tokio::test]
    async fn web_runtime_invalid_unix_socket_targets_are_preserved_or_rejected() {
        let directory = tempfile::tempdir().unwrap();
        let regular = directory.path().join("regular");
        std::fs::write(&regular, b"keep").unwrap();
        assert_eq!(
            prepare_unix_socket(regular.to_str().unwrap())
                .await
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::AddrInUse
        );
        assert_eq!(std::fs::read(&regular).unwrap(), b"keep");

        let link = directory.path().join("link");
        std::os::unix::fs::symlink(&regular, &link).unwrap();
        assert_eq!(
            prepare_unix_socket(link.to_str().unwrap())
                .await
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::AddrInUse
        );
        assert!(link.exists());
        assert_eq!(std::fs::read(&regular).unwrap(), b"keep");

        let options = unix_bind("", 0o777);
        assert_eq!(
            bind_unix_socket(&options).await.unwrap_err().kind(),
            std::io::ErrorKind::InvalidInput
        );
    }

    #[tokio::test]
    async fn web_runtime_response_capacity_is_held_until_the_body_finishes() {
        let runtime = WebRequestRuntime::new(1).unwrap();
        let permit = runtime.permits.clone().acquire_owned().await.unwrap();
        let mut response = ResponseLifetime::new(Body::from("ok"), permit, None);
        assert_eq!(runtime.permits.available_permits(), 0);
        assert_eq!(&response.next().await.unwrap().unwrap()[..], b"ok");
        assert!(response.next().await.is_none());
        assert_eq!(runtime.permits.available_permits(), 1);
    }

    #[tokio::test]
    async fn web_runtime_localhost_binds_every_resolved_address() {
        let mut expected = tokio::net::lookup_host("localhost:0")
            .await
            .unwrap()
            .map(|address| address.ip())
            .collect::<Vec<_>>();
        expected.sort_unstable();
        expected.dedup();
        let mut actual = bind_tcp("localhost:0")
            .await
            .unwrap()
            .iter()
            .map(|listener| listener.local_addr().unwrap().ip())
            .collect::<Vec<_>>();
        actual.sort_unstable();
        actual.dedup();
        assert_eq!(actual, expected);
    }

    #[tokio::test]
    async fn web_runtime_abstract_unix_socket_matches_platform_support() {
        let path = format!("@mastodon-test-{}", std::process::id());
        let result = bind_unix_socket(&unix_bind(path, 0o777)).await;
        #[cfg(any(target_os = "linux", target_os = "android"))]
        assert!(matches!(result, Ok((_, None))));
        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        assert_eq!(result.unwrap_err().kind(), std::io::ErrorKind::Unsupported);
    }
}
