use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use mastodon::app::lib::cache_buster::CacheBuster;
use mastodon::app::lib::connection_pool::{PoolError, Pooled, SharedConnectionPool};
use mastodon::app::lib::request::{
    Environment, Error, HttpClient, PreparedRequest, Transport, TransportError,
};
use mastodon::app::lib::request_pool::{self, Event, RequestPool, RequestPoolError, Settings};
use mastodon::config::cache_buster::CacheBusterConfig;
use mastodon::config::env::Env;
use mastodon::vendor::cidr::Cidr;

const DATE: &str = "Wed, 21 Oct 2015 07:28:00 GMT";

struct Server {
    base: String,
    connections: Arc<AtomicUsize>,
    heads: Arc<Mutex<Vec<String>>>,
}

fn read_head(socket: &mut impl Read) -> Option<String> {
    let mut seen = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        match socket.read(&mut byte) {
            Ok(1) => {
                seen.push(byte[0]);
                if seen.ends_with(b"\r\n\r\n") {
                    return Some(String::from_utf8_lossy(&seen).into_owned());
                }
            }
            _ => return None,
        }
    }
}

fn serve(body: &'static str, close_after: Option<usize>) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().unwrap().port();
    let connections = Arc::new(AtomicUsize::new(0));
    let heads = Arc::new(Mutex::new(Vec::new()));

    let counter = Arc::clone(&connections);
    let recorded = Arc::clone(&heads);
    thread::spawn(move || {
        while let Ok((mut socket, _)) = listener.accept() {
            counter.fetch_add(1, Ordering::SeqCst);
            let recorded = Arc::clone(&recorded);
            thread::spawn(move || {
                let mut served = 0usize;
                while let Some(head) = read_head(&mut socket) {
                    recorded.lock().unwrap().push(head);
                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\n\r\n{body}",
                        body.len()
                    );
                    if socket.write_all(response.as_bytes()).is_err() {
                        return;
                    }
                    let _ = socket.flush();
                    served += 1;
                    if close_after == Some(served) {
                        return;
                    }
                }
            });
        }
    });

    Server {
        base: format!("http://127.0.0.1:{port}"),
        connections,
        heads,
    }
}

fn environment() -> Environment {
    Environment {
        user_agent: "Mastodon/test".to_owned(),
        transport: Transport::default(),
        exceptions: vec![Cidr::parse("127.0.0.0/8").expect("cidr")],
    }
}

fn get(url: &str) -> PreparedRequest {
    PreparedRequest::new("get", url, DATE, None, &environment()).expect("build")
}

fn settings(size: usize) -> Settings {
    Settings {
        size,
        max_idle_time: 30.0,
        reaper_frequency: 0.0,
        wait_timeout: 0.5,
    }
}

fn fetch(pool: &RequestPool, site: &str, url: &str) -> Result<Vec<u8>, RequestPoolError> {
    let request = get(url);
    pool.with(site, |client| {
        request.perform_with(client, None, |response| {
            response.body_with_limit(1024).unwrap_or_default()
        })
    })
}

#[test]
fn one_site_keeps_one_connection_across_requests() {
    let server = serve("Hello!", None);
    let pool = RequestPool::new(settings(512));

    for _ in 0..3 {
        let body = fetch(&pool, &server.base, &format!("{}/", server.base)).expect("perform");
        assert_eq!(body, b"Hello!");
    }

    assert_eq!(server.connections.load(Ordering::SeqCst), 1);
    assert_eq!(server.heads.lock().unwrap().len(), 3);
    assert_eq!(pool.size(), 1);
}

#[test]
fn a_persistent_request_advertises_keep_alive() {
    let server = serve("Hello!", None);
    let pool = RequestPool::new(settings(512));
    fetch(&pool, &server.base, &format!("{}/", server.base)).expect("perform");

    let heads = server.heads.lock().unwrap();
    assert!(heads[0].contains("Connection: Keep-Alive"), "{}", heads[0]);
}

#[test]
fn a_one_shot_request_still_asks_the_peer_to_close() {
    let server = serve("Hello!", None);
    let request = get(&format!("{}/", server.base));
    let mut response = request.perform(None).expect("perform");
    assert_eq!(response.body_with_limit(1024).unwrap(), b"Hello!");

    let heads = server.heads.lock().unwrap();
    assert!(heads[0].contains("Connection: close"), "{}", heads[0]);
}

#[test]
fn different_sites_get_different_connections() {
    let one = serve("one", None);
    let two = serve("two", None);
    let pool = RequestPool::new(settings(512));

    assert_eq!(
        fetch(&pool, &one.base, &format!("{}/", one.base)).unwrap(),
        b"one"
    );
    assert_eq!(
        fetch(&pool, &two.base, &format!("{}/", two.base)).unwrap(),
        b"two"
    );

    assert_eq!(pool.size(), 2);
    assert_eq!(one.connections.load(Ordering::SeqCst), 1);
    assert_eq!(two.connections.load(Ordering::SeqCst), 1);
}

#[test]
fn a_peer_that_drops_a_pooled_connection_is_retried_once() {
    let server = serve("Hello!", Some(1));
    let pool = RequestPool::new(settings(512));

    assert_eq!(
        fetch(&pool, &server.base, &format!("{}/", server.base)).unwrap(),
        b"Hello!"
    );
    assert_eq!(
        fetch(&pool, &server.base, &format!("{}/", server.base)).unwrap(),
        b"Hello!"
    );

    assert!(server.connections.load(Ordering::SeqCst) >= 2);
}

#[test]
fn a_fresh_connection_that_cannot_connect_is_not_retried() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let base = format!("http://127.0.0.1:{port}");

    let pool = RequestPool::new(settings(512));
    let error = fetch(&pool, &base, &format!("{base}/")).expect_err("refused");
    assert!(
        matches!(
            error,
            RequestPoolError::Request(Error::Transport(TransportError::ConnectFailed(_)))
        ),
        "{error:?}"
    );
}

#[test]
fn the_reaper_closes_an_idle_connection() {
    let server = serve("Hello!", None);
    let pool = RequestPool::new(Settings {
        size: 512,
        max_idle_time: 1.0,
        reaper_frequency: 0.1,
        wait_timeout: 0.5,
    });
    let seen: Arc<Mutex<Vec<Event>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    pool.instrument(move |event| sink.lock().unwrap().push(event.clone()));

    fetch(&pool, &server.base, &format!("{}/", server.base)).expect("perform");
    assert_eq!(pool.size(), 1);

    thread::sleep(Duration::from_millis(1_400));
    assert_eq!(pool.size(), 0);

    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].host, server.base);
    assert!(seen[0].miss);
}

#[test]
fn a_reused_connection_is_not_a_miss() {
    let server = serve("Hello!", None);
    let pool = RequestPool::new(settings(512));
    let seen: Arc<Mutex<Vec<Event>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    pool.instrument(move |event| sink.lock().unwrap().push(event.clone()));

    fetch(&pool, &server.base, &format!("{}/", server.base)).expect("perform");
    fetch(&pool, &server.base, &format!("{}/", server.base)).expect("perform");

    let seen = seen.lock().unwrap();
    assert_eq!(
        seen.iter().map(|event| event.miss).collect::<Vec<bool>>(),
        [true, false]
    );
}

#[test]
fn the_pool_grows_with_the_threads_using_it() {
    let server = serve("Hello!", None);
    let pool = Arc::new(RequestPool::new(settings(512)));

    let handles: Vec<_> = (0..5)
        .map(|_| {
            let pool = Arc::clone(&pool);
            let base = server.base.clone();
            thread::spawn(move || {
                fetch(&pool, &base, &format!("{base}/")).expect("perform");
                thread::sleep(Duration::from_millis(50));
            })
        })
        .collect();
    for handle in handles {
        handle.join().expect("join");
    }

    assert!(pool.size() > 1, "size was {}", pool.size());
}

#[test]
fn a_full_pool_throws_away_the_most_recent_idle_connection() {
    let one = serve("one", None);
    let two = serve("two", None);
    let pool = RequestPool::new(settings(1));

    fetch(&pool, &one.base, &format!("{}/", one.base)).expect("perform");
    fetch(&pool, &two.base, &format!("{}/", two.base)).expect("perform");

    assert_eq!(pool.size(), 1);
    fetch(&pool, &one.base, &format!("{}/", one.base)).expect("perform");
    assert_eq!(one.connections.load(Ordering::SeqCst), 2);
}

#[test]
fn a_pool_that_can_create_nothing_times_out() {
    let pool = RequestPool::new(Settings {
        size: 0,
        max_idle_time: 30.0,
        reaper_frequency: 0.0,
        wait_timeout: 0.05,
    });
    let error = pool
        .with("http://example.com", |_client| Ok(()))
        .expect_err("timeout");
    assert_eq!(error, RequestPoolError::Timeout);
}

#[test]
fn a_persistent_client_refuses_another_origin() {
    let server = serve("Hello!", None);
    let mut client = HttpClient::persistent(&server.base, 30);
    let request = get("http://127.0.0.2:1/");
    let error = request
        .perform_with(&mut client, None, |_| ())
        .expect_err("state error");
    assert!(
        matches!(error, Error::Transport(TransportError::PersistenceState(_))),
        "{error:?}"
    );
}

#[test]
fn the_pool_size_reads_the_environment_the_way_to_i_does() {
    let mut environment = Env::new();
    assert_eq!(request_pool::max_pool_size(&environment), 512);

    environment.insert("MAX_REQUEST_POOL_SIZE".to_owned(), "16".to_owned());
    assert_eq!(request_pool::max_pool_size(&environment), 16);

    environment.insert("MAX_REQUEST_POOL_SIZE".to_owned(), "32flowers".to_owned());
    assert_eq!(request_pool::max_pool_size(&environment), 32);

    environment.insert("MAX_REQUEST_POOL_SIZE".to_owned(), "".to_owned());
    assert_eq!(request_pool::max_pool_size(&environment), 0);

    environment.insert("MAX_REQUEST_POOL_SIZE".to_owned(), "-4".to_owned());
    assert_eq!(request_pool::max_pool_size(&environment), 0);
}

struct Fake {
    site: String,
    id: usize,
    closed: Arc<AtomicUsize>,
}

impl Pooled for Fake {
    fn site(&self) -> &str {
        &self.site
    }

    fn in_use(&self) -> bool {
        false
    }

    fn dead(&self) -> bool {
        false
    }

    fn seconds_idle(&self) -> f64 {
        0.0
    }

    fn close(&mut self) {
        self.closed.fetch_add(1, Ordering::SeqCst);
    }
}

#[test]
fn a_nested_checkout_of_the_same_tag_reuses_the_connection() {
    let closed = Arc::new(AtomicUsize::new(0));
    let next = Arc::new(AtomicUsize::new(0));
    let made = Arc::clone(&next);
    let closes = Arc::clone(&closed);
    let pool: SharedConnectionPool<Fake> =
        SharedConnectionPool::new(4, Duration::from_millis(50), 30.0, move |site| Fake {
            site: site.to_owned(),
            id: made.fetch_add(1, Ordering::SeqCst),
            closed: Arc::clone(&closes),
        });

    let ids = pool
        .with("a", |outer| {
            let outer_id = outer.borrow().id;
            let inner_id = pool.with("a", |inner| inner.borrow().id).expect("nested");
            let other_id = pool
                .with("b", |other| other.borrow().id)
                .expect("other tag");
            (outer_id, inner_id, other_id)
        })
        .expect("outer");

    assert_eq!(ids.0, ids.1);
    assert_ne!(ids.0, ids.2);
    assert_eq!(next.load(Ordering::SeqCst), 2);
    assert_eq!(pool.size(), 2);
    assert_eq!(closed.load(Ordering::SeqCst), 0);
}

#[test]
fn an_exhausted_pool_reports_a_timeout() {
    let pool: SharedConnectionPool<Fake> =
        SharedConnectionPool::new(0, Duration::from_millis(20), 30.0, |site| Fake {
            site: site.to_owned(),
            id: 0,
            closed: Arc::new(AtomicUsize::new(0)),
        });
    assert_eq!(pool.with("a", |_| ()), Err(PoolError::Timeout));
}

fn cache_buster(
    secret_header: Option<&str>,
    secret: Option<&str>,
    method: Option<&str>,
) -> CacheBuster {
    CacheBuster::new(&CacheBusterConfig {
        enabled: true,
        secret_header: secret_header.map(str::to_owned),
        secret: secret.map(str::to_owned),
        http_method: method.map(str::to_owned),
    })
}

#[test]
fn the_cache_buster_purges_with_get_by_default() {
    let server = serve("", None);
    let pool = RequestPool::new(settings(512));
    let url = format!("{}/test_purge", server.base);

    let code = cache_buster(None, None, None)
        .bust(&pool, &environment(), DATE, &url)
        .expect("bust");

    assert_eq!(code, 200);
    let heads = server.heads.lock().unwrap();
    assert_eq!(heads.len(), 1);
    assert!(
        heads[0].starts_with("GET /test_purge HTTP/1.1\r\n"),
        "{}",
        heads[0]
    );
    assert!(!heads[0].contains("X-Purge-Secret"), "{}", heads[0]);
}

#[test]
fn the_cache_buster_uses_the_configured_method_and_secret_header() {
    let server = serve("", None);
    let pool = RequestPool::new(settings(512));
    let url = format!("{}/test_purge", server.base);

    cache_buster(Some("X-Purge-Secret"), Some("s3cret"), Some("purge"))
        .bust(&pool, &environment(), DATE, &url)
        .expect("bust");

    let heads = server.heads.lock().unwrap();
    assert!(
        heads[0].starts_with("PURGE /test_purge HTTP/1.1\r\n"),
        "{}",
        heads[0]
    );
    assert!(heads[0].contains("X-Purge-Secret: s3cret"), "{}", heads[0]);
}

#[test]
fn the_cache_buster_skips_a_blank_secret_or_header() {
    let server = serve("", None);
    let pool = RequestPool::new(settings(512));
    let url = format!("{}/test_purge", server.base);

    cache_buster(Some("X-Purge-Secret"), Some(""), None)
        .bust(&pool, &environment(), DATE, &url)
        .expect("bust");
    cache_buster(Some(""), Some("s3cret"), None)
        .bust(&pool, &environment(), DATE, &url)
        .expect("bust");

    let heads = server.heads.lock().unwrap();
    assert_eq!(heads.len(), 2);
    for head in heads.iter() {
        assert!(!head.contains("X-Purge-Secret"), "{head}");
    }
}

#[test]
fn the_cache_buster_config_reads_the_environment() {
    let mut environment = Env::new();
    let config = CacheBusterConfig::from_env(&environment);
    assert!(!config.enabled);
    assert_eq!(config.secret_header, None);
    assert_eq!(config.secret, None);
    assert_eq!(config.http_method.as_deref(), Some("GET"));

    environment.insert("CACHE_BUSTER_ENABLED".to_owned(), "true".to_owned());
    environment.insert(
        "CACHE_BUSTER_SECRET_HEADER".to_owned(),
        "X-Secret".to_owned(),
    );
    environment.insert("CACHE_BUSTER_SECRET".to_owned(), "".to_owned());
    environment.insert("CACHE_BUSTER_HTTP_METHOD".to_owned(), "".to_owned());
    let config = CacheBusterConfig::from_env(&environment);
    assert!(config.enabled);
    assert_eq!(config.secret_header.as_deref(), Some("X-Secret"));
    assert_eq!(config.secret.as_deref(), Some(""));
    assert_eq!(config.http_method, None);
    assert_eq!(
        CacheBuster::new(&config),
        CacheBuster::new(&CacheBusterConfig {
            enabled: true,
            secret_header: Some("X-Secret".to_owned()),
            secret: Some(String::new()),
            http_method: Some("GET".to_owned()),
        })
    );
}
