use std::sync::Mutex;

use redis::Commands;

use crate::app::helpers::json_ld_helper::ContextCache;

pub struct RedisContextCache {
    connection: Mutex<Option<redis::Connection>>,
    client: Option<redis::Client>,
    expires_in_seconds: u64,
}

impl RedisContextCache {
    pub fn open(url: &str, expires_in_seconds: u64) -> Self {
        Self {
            connection: Mutex::new(None),
            client: redis::Client::open(url).ok(),
            expires_in_seconds,
        }
    }

    pub fn from_process() -> Self {
        Self::open(
            &super::redis::base_url(crate::config::env::process()),
            crate::app::helpers::json_ld_helper::CONTEXT_CACHE_EXPIRES_IN_SECONDS,
        )
    }

    fn with_connection<T>(
        &self,
        run: impl FnOnce(&mut redis::Connection) -> Option<T>,
    ) -> Option<T> {
        let client = self.client.as_ref()?;
        let mut guard = self.connection.lock().ok()?;
        if guard.is_none() {
            *guard = client.get_connection().ok();
        }
        let outcome = run(guard.as_mut()?);
        if outcome.is_none() {
            *guard = None;
        }
        outcome
    }
}

impl ContextCache for RedisContextCache {
    fn read(&self, key: &str) -> Option<String> {
        let key = super::cache::normalize_key(key);
        self.with_connection(|connection| connection.get::<_, Option<String>>(&key).ok())
            .flatten()
    }

    fn write(&self, key: &str, body: &str) {
        let key = super::cache::normalize_key(key);
        self.with_connection(|connection| {
            connection
                .set_ex::<_, _, ()>(&key, body, self.expires_in_seconds)
                .ok()
        });
    }
}
