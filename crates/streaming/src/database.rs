//! Streaming's handle on its database pool. The server opens the pool with the same settings as
//! web and the worker, so `DATABASE_URL`, `DB_*` and `DB_SSLMODE` mean the same thing everywhere.

use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;

use sqlx::pool::PoolConnection;
use sqlx::{PgPool, Postgres};

use crate::errors::StreamingError;

/// Streaming's pool size when `DB_POOL` is unset, as in Mastodon's streaming server.
pub const DEFAULT_POOL: u32 = 10;

/// The pool, plus how many requests are waiting for one of its connections: sqlx does not count
/// them, and the `pg_pool_waiting_queries` metric reports them.
#[derive(Clone)]
pub struct Database {
    pool: PgPool,
    waiting: Arc<AtomicI64>,
}

impl Database {
    pub fn new(pool: PgPool) -> Self {
        Self {
            pool,
            waiting: Arc::default(),
        }
    }

    pub async fn acquire(&self) -> Result<PoolConnection<Postgres>, StreamingError> {
        let _waiting = Waiting::start(&self.waiting);
        self.pool.acquire().await.map_err(database_error)
    }

    pub fn size(&self) -> i64 {
        i64::from(self.pool.size())
    }

    pub fn idle(&self) -> i64 {
        i64::try_from(self.pool.num_idle()).unwrap_or(i64::MAX)
    }

    pub fn waiting(&self) -> i64 {
        self.waiting.load(Ordering::Relaxed)
    }
}

pub fn database_error(err: sqlx::Error) -> StreamingError {
    StreamingError::Internal(format!("Database error: {err}"))
}

/// Counts one waiting request until it is dropped, even when its task is cancelled.
struct Waiting<'a>(&'a AtomicI64);

impl<'a> Waiting<'a> {
    fn start(count: &'a AtomicI64) -> Self {
        count.fetch_add(1, Ordering::Relaxed);
        Self(count)
    }
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cancelled_wait_is_uncounted() {
        let count = AtomicI64::new(0);
        let waiting = Waiting::start(&count);
        assert_eq!(count.load(Ordering::Relaxed), 1);
        drop(waiting);
        assert_eq!(count.load(Ordering::Relaxed), 0);
    }
}
