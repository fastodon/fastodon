use std::sync::{Arc, OnceLock, Weak};
use std::time::{Duration, Instant};

use crate::app::lib::connection_pool::{PoolError, Pooled, SharedConnectionPool};
use crate::app::lib::request::{Error, HttpClient};
use crate::config::env::{self, Env};
use crate::vendor::ruby_coerce;

pub const MAX_IDLE_TIME: f64 = 30.0;
pub const REAPER_FREQUENCY: f64 = 30.0;
pub const WAIT_TIMEOUT: f64 = 5.0;
pub const DEFAULT_MAX_POOL_SIZE: i64 = 512;

pub fn max_pool_size(environment: &Env) -> usize {
    let raw = env::get(environment, "MAX_REQUEST_POOL_SIZE")
        .map_or(DEFAULT_MAX_POOL_SIZE, ruby_coerce::to_i);
    usize::try_from(raw).unwrap_or(0)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settings {
    pub size: usize,
    pub max_idle_time: f64,
    pub reaper_frequency: f64,
    pub wait_timeout: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            size: DEFAULT_MAX_POOL_SIZE as usize,
            max_idle_time: MAX_IDLE_TIME,
            reaper_frequency: REAPER_FREQUENCY,
            wait_timeout: WAIT_TIMEOUT,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub host: String,
    pub miss: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RequestPoolError {
    Timeout,
    Request(Error),
}

impl From<Error> for RequestPoolError {
    fn from(error: Error) -> Self {
        RequestPoolError::Request(error)
    }
}

impl From<PoolError> for RequestPoolError {
    fn from(_: PoolError) -> Self {
        RequestPoolError::Timeout
    }
}

pub struct Connection {
    site: String,
    client: HttpClient,
    keep_alive_timeout: u64,
    last_used_at: Option<Instant>,
    created_at: Instant,
    in_use: bool,
    dead: bool,
    fresh: bool,
}

impl Connection {
    pub fn new(site: &str, keep_alive_timeout: u64) -> Self {
        Self {
            site: site.to_owned(),
            client: HttpClient::persistent(site, keep_alive_timeout),
            keep_alive_timeout,
            last_used_at: None,
            created_at: Instant::now(),
            in_use: false,
            dead: false,
            fresh: true,
        }
    }

    pub fn site(&self) -> &str {
        &self.site
    }

    pub fn fresh(&self) -> bool {
        self.fresh
    }

    pub fn dead(&self) -> bool {
        self.dead
    }

    pub fn in_use(&self) -> bool {
        self.in_use
    }

    pub fn is_connected(&self) -> bool {
        self.client.is_connected()
    }

    pub fn seconds_idle(&self) -> f64 {
        self.last_used_at
            .unwrap_or(self.created_at)
            .elapsed()
            .as_secs_f64()
    }

    pub fn close(&mut self) {
        self.client.close();
    }

    pub fn using<R>(
        &mut self,
        block: impl Fn(&mut HttpClient) -> Result<R, Error>,
    ) -> Result<R, Error> {
        self.last_used_at = Some(Instant::now());
        self.in_use = true;

        let mut retries = 0usize;
        let outcome = loop {
            match block(&mut self.client) {
                Ok(value) => break Ok(value),
                Err(error) if error.is_connection_error() => {
                    self.close();
                    if self.fresh || retries > 0 {
                        break Err(error);
                    }
                    self.client = HttpClient::persistent(&self.site, self.keep_alive_timeout);
                    retries += 1;
                }
                Err(error) => {
                    self.close();
                    self.dead = true;
                    break Err(error);
                }
            }
        };

        self.fresh = false;
        self.in_use = false;
        outcome
    }
}

impl Pooled for Connection {
    fn site(&self) -> &str {
        &self.site
    }

    fn in_use(&self) -> bool {
        self.in_use
    }

    fn dead(&self) -> bool {
        self.dead
    }

    fn seconds_idle(&self) -> f64 {
        Connection::seconds_idle(self)
    }

    fn close(&mut self) {
        Connection::close(self);
    }
}

type Instrumenter = Box<dyn Fn(&Event) + Send + Sync>;

pub struct RequestPool {
    pool: Arc<SharedConnectionPool<Connection>>,
    instrumenter: OnceLock<Instrumenter>,
}

static CURRENT: OnceLock<RequestPool> = OnceLock::new();

impl RequestPool {
    pub fn current() -> &'static RequestPool {
        CURRENT.get_or_init(|| {
            RequestPool::new(Settings {
                size: max_pool_size(env::process()),
                ..Settings::default()
            })
        })
    }

    pub fn new(settings: Settings) -> Self {
        let keep_alive_timeout = settings.max_idle_time.max(0.0) as u64;
        let pool = Arc::new(SharedConnectionPool::new(
            settings.size,
            Duration::from_secs_f64(settings.wait_timeout.max(0.0)),
            settings.max_idle_time,
            move |site| Connection::new(site, keep_alive_timeout),
        ));
        Reaper::run(Arc::downgrade(&pool), settings.reaper_frequency);
        Self {
            pool,
            instrumenter: OnceLock::new(),
        }
    }

    pub fn instrument(&self, instrumenter: impl Fn(&Event) + Send + Sync + 'static) {
        let _ = self.instrumenter.set(Box::new(instrumenter));
    }

    pub fn size(&self) -> usize {
        self.pool.size()
    }

    pub fn flush(&self) {
        self.pool.flush();
    }

    pub fn with<R>(
        &self,
        site: &str,
        block: impl Fn(&mut HttpClient) -> Result<R, Error>,
    ) -> Result<R, RequestPoolError> {
        self.pool
            .with(site, |cell| {
                let mut connection = cell.borrow_mut();
                let event = Event {
                    host: connection.site().to_owned(),
                    miss: connection.fresh(),
                };
                if let Some(instrumenter) = self.instrumenter.get() {
                    instrumenter(&event);
                }
                connection.using(block)
            })
            .map_err(RequestPoolError::from)?
            .map_err(RequestPoolError::from)
    }
}

struct Reaper;

impl Reaper {
    fn run(pool: Weak<SharedConnectionPool<Connection>>, frequency: f64) {
        if frequency <= 0.0 || frequency.is_nan() {
            return;
        }
        let period = Duration::from_secs_f64(frequency);
        std::thread::spawn(move || loop {
            std::thread::sleep(period);
            match pool.upgrade() {
                Some(pool) => pool.flush(),
                None => return,
            }
        });
    }
}
