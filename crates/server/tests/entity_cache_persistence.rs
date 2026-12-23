static BINARIES: std::sync::LazyLock<mastodon::models::media_attachment::Binaries> =
    std::sync::LazyLock::new(mastodon::models::media_attachment::Binaries::from_process);

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use mastodon::app::lib::inline_renderer::Renderer;
use mastodon::app::lib::request::{Environment, Transport};
use mastodon::app::services::activitypub_process_activity_service::{ActorVerifier, Context};
use mastodon::config::{Env, MastodonConfig, RailsEnv};
use mastodon::models::account::AccountRow;
use mastodon::models::concerns::attachmentable::Storage;
use mastodon::support::paperclip::storage::Backend;
use mastodon::vendor::cidr::Cidr;
use mastodon::vendor::json_ld::context::NoRemoteContexts;
use redis::AsyncCommands;
use sqlx::postgres::PgPoolOptions;

fn serve() -> (String, mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().unwrap().port();
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        for _ in 0..2 {
            let Ok((mut socket, _)) = listener.accept() else {
                return;
            };
            let mut head = Vec::new();
            let mut byte = [0u8; 1];
            while socket.read(&mut byte).unwrap_or(0) == 1 {
                head.push(byte[0]);
                if head.ends_with(b"\r\n\r\n") {
                    break;
                }
            }
            let _ = tx.send(String::from_utf8_lossy(&head).into_owned());
            let _ = socket.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n");
            let _ = socket.flush();
        }
    });
    (format!("http://127.0.0.1:{port}/status"), rx)
}

struct RefusingVerifier;

impl ActorVerifier for RefusingVerifier {
    fn verify_actor(
        &self,
        _: &serde_json::Value,
    ) -> impl std::future::Future<Output = mastodon::error::AppResult<Option<AccountRow>>> {
        std::future::ready(Ok(None))
    }
}

#[tokio::test]
async fn status_fetches_once_and_caches_for_seven_days() {
    let redis_url =
        std::env::var("TEST_REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379".to_owned());
    let client = redis::Client::open(redis_url).unwrap();
    let Ok(mut redis) = redis::aio::ConnectionManager::new(client).await else {
        eprintln!("skipping: Redis unavailable");
        return;
    };
    let pool = PgPoolOptions::new()
        .connect_lazy("postgresql://localhost/mastodon_test")
        .unwrap();
    let (url, requests) = serve();
    let name = mastodon::app::lib::entity_cache::to_key("status", &[Some(&url)]);
    let key = mastodon::config::cache::normalize_key(&name);
    let _: usize = redis.del(&key).await.unwrap();

    let env: Env = [("LOCAL_DOMAIN".to_owned(), "local.test".to_owned())]
        .into_iter()
        .collect();
    let renderer = Renderer::resolve(&env, RailsEnv::Test);
    let config = MastodonConfig::default();
    let loader = NoRemoteContexts;
    let options = mastodon::config::paperclip::resolve(&env, RailsEnv::Test, "/srv/mastodon");
    let store = Backend::Filesystem;
    let storage = Storage {
        options: &options,
        store: &store,
    };
    let environment = Environment {
        user_agent: "Mastodon/test".to_owned(),
        transport: Transport::default(),
        exceptions: vec![Cidr::parse("127.0.0.0/8").unwrap()],
    };
    let date = httpdate::fmt_http_date(std::time::SystemTime::now());
    let mut context = Context {
        pool: &pool,
        redis: &mut redis,
        tag_manager: &renderer.tag_manager,
        ostatus: &renderer.ctx.ostatus,
        routes: &renderer.ctx.routes,
        uris: &renderer.ctx.uris,
        ap_ctx: &renderer.ctx,
        config: &config,
        environment: &environment,
        loader: &loader,
        s3_permissions: "public-read",
        cache_buster_enabled: false,
        ffprobe_binary: std::path::Path::new("ffprobe"),
        binaries: &BINARIES,
        date: &date,
        now: chrono::Utc::now(),
    };

    assert_eq!(
        mastodon::app::lib::entity_cache::status(&RefusingVerifier, &mut context, &storage, &url)
            .await
            .unwrap(),
        None
    );
    assert!(requests.recv_timeout(Duration::from_secs(1)).is_ok());
    assert_eq!(
        mastodon::app::lib::entity_cache::status(&RefusingVerifier, &mut context, &storage, &url)
            .await
            .unwrap(),
        None
    );
    assert!(requests.recv_timeout(Duration::from_millis(100)).is_err());
    let ttl: i64 = context.redis.ttl(&key).await.unwrap();
    assert!((mastodon::app::lib::entity_cache::MAX_EXPIRATION - 2
        ..=mastodon::app::lib::entity_cache::MAX_EXPIRATION)
        .contains(&ttl));
    // `nil`, cached.
    assert_eq!(
        mastodon::config::cache::read(&mut *context.redis, &name)
            .await
            .unwrap(),
        Some(serde_json::Value::Null)
    );
    let _: usize = context.redis.del(&key).await.unwrap();
}
