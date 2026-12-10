//! `AccountReachFilter`: an approximation, with bloom filters, of the set of servers that know a
//! local account. Servers fetching the actor with a signature are recorded, so an account deletion
//! is only delivered to them.
//!
//! The filters start small and larger ones are added as they fill up, until the account has
//! reached so many servers that the filter is "saturated" and dropped.

use std::time::Duration;

use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};
use crate::models::concerns::lockable;
use crate::vendor::bloom_fit::BloomFit;
use crate::vendor::msgpack::{self, Value};

/// The ideal false positive rate of each filter.
pub const TARGET_FALSE_POSITIVE_RATE: f64 = 0.0001;

/// The rate tolerated for the largest filter, past which the reach filter is saturated.
pub const TARGET_SATURATION_FALSE_POSITIVE_RATE: f64 = 0.75;

/// The capacity of each successive filter.
pub const BLOOM_FILTER_TARGET_CAPACITIES: [i64; 6] = [50, 100, 350, 1_000, 1_500, 5_000];

/// How many queued hosts are added at a time.
pub const BATCH_SIZE: usize = 500;

/// `DEBOUNCE_DELAY`, before `UpdateAccountReachWorker` adds the queued hosts.
pub const DEBOUNCE_DELAY_SECONDS: f64 = 5.0 * 60.0;

const LOCK_AUTORELEASE: Duration = Duration::from_secs(5 * 60);

const COLUMNS: &str = "id, account_id, bloom_filter, salt, saturated";

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SerializerError {
    #[error(transparent)]
    Msgpack(#[from] msgpack::Error),
    #[error(transparent)]
    BloomFit(#[from] crate::vendor::bloom_fit::Error),
}

/// `AccountReachFilter::BloomFilterSerializer.load`: msgpack of the filters' `marshal_dump`s; an
/// earlier version stored a single filter.
pub fn load_bloom_filters(value: Option<&[u8]>) -> Result<Vec<BloomFit>, SerializerError> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    let value = msgpack::unpack(value)?;
    let items = value.as_array().unwrap_or_default();
    let filters = if matches!(items.first(), Some(Value::Array(_))) {
        items.to_vec()
    } else {
        vec![value.clone()]
    };
    Ok(filters
        .iter()
        .map(BloomFit::marshal_load)
        .collect::<Result<_, _>>()?)
}

/// `AccountReachFilter::BloomFilterSerializer.dump`.
pub fn dump_bloom_filters(filters: &[BloomFit]) -> Option<Vec<u8>> {
    (!filters.is_empty()).then(|| {
        msgpack::pack(&Value::Array(
            filters.iter().map(BloomFit::marshal_dump).collect(),
        ))
    })
}

fn queue_key(id: i64) -> String {
    format!("account_reach:{id}:to_add")
}

fn lock_name(id: i64) -> String {
    format!("consolidate_account_reach_filter:{id}")
}

fn serializer_error(error: SerializerError) -> AppError {
    AppError::Internal(format!("account reach filter: {error}"))
}

fn lock_error(error: lockable::Error) -> AppError {
    match error {
        lockable::Error::Redis(error) => AppError::Redis(error),
        lockable::Error::RaceCondition(error) => AppError::Internal(error.to_string()),
    }
}

/// `Addressable::URI.parse(url).normalized_host`.
fn normalized_host(url: &str) -> AppResult<Option<String>> {
    Ok(crate::vendor::addressable_uri::Uri::parse_str(url)
        .map_err(|error| AppError::Internal(format!("{url}: {error:?}")))?
        .normalized_host())
}

#[derive(sqlx::FromRow)]
struct Row {
    id: i64,
    account_id: i64,
    bloom_filter: Option<Vec<u8>>,
    salt: String,
    saturated: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AccountReachFilter {
    pub id: i64,
    pub account_id: i64,
    pub salt: String,
    pub saturated: bool,
    pub bloom_filters: Vec<BloomFit>,
}

impl TryFrom<Row> for AccountReachFilter {
    type Error = SerializerError;

    fn try_from(row: Row) -> Result<Self, Self::Error> {
        Ok(Self {
            id: row.id,
            account_id: row.account_id,
            bloom_filters: load_bloom_filters(row.bloom_filter.as_deref())?,
            salt: row.salt,
            saturated: row.saturated,
        })
    }
}

/// Whether `before_create :prepare_reach_filter` builds a filter for a new local account:
/// `actors_require_signature?` with the stored `authorized_fetch` setting.
pub async fn actors_require_signature_on_create(
    connection: &mut sqlx::PgConnection,
) -> AppResult<bool> {
    let stored: Option<Option<String>> =
        sqlx::query_scalar("SELECT value FROM settings WHERE var = 'authorized_fetch'")
            .fetch_optional(&mut *connection)
            .await?;
    let setting = crate::models::setting::decode_column(stored.flatten().as_deref())
        .map_err(|error| AppError::Internal(error.to_string()))?;
    let env = crate::config::env::process();
    let mode = crate::app::helpers::authorized_fetch_helper::Mode::resolve(
        crate::config::env::get(env, "AUTHORIZED_FETCH"),
        &setting,
    );
    let limited =
        crate::config::MastodonConfig::resolve(env, crate::config::RailsEnv::from_env(env))
            .limited_federation_mode;
    Ok(crate::app::helpers::authorized_fetch_helper::actors_require_signature(mode, limited))
}

/// `build_reach_filter`, saved with the account: an empty filter with a fresh salt.
pub async fn create_for(connection: &mut sqlx::PgConnection, account_id: i64) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO account_reach_filters (account_id, salt, saturated, created_at, updated_at) \
         VALUES ($1, $2, FALSE, now(), now())",
    )
    .bind(account_id)
    .bind(crate::vendor::secure_random::alphanumeric(4))
    .execute(connection)
    .await?;
    Ok(())
}

/// `AccountReachFilter.record_reach_for`: queues the host of the inbox of a server that fetched
/// the account, without loading the (possibly large) row. Without `actors_require_signature?`
/// not every fetch is seen, so the filter is dropped instead.
pub async fn record_reach_for(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    actors_require_signature: bool,
    account_id: i64,
    inbox_url: Option<&str>,
) -> AppResult<()> {
    if !actors_require_signature {
        destroy_for(pool, account_id).await?;
        return Ok(());
    }
    // There is no way to tell the remote server about it.
    let Some(inbox_url) = inbox_url.filter(|url| !crate::vendor::ruby_string::is_blank(url)) else {
        return Ok(());
    };
    let id: Option<i64> = sqlx::query_scalar(
        "SELECT id FROM account_reach_filters WHERE account_id = $1 AND saturated = FALSE LIMIT 1",
    )
    .bind(account_id)
    .fetch_optional(pool)
    .await?;
    let Some(id) = id else {
        return Ok(());
    };
    // redis-client refuses a nil argument, which a host-less inbox URL would give.
    let host = normalized_host(inbox_url)?
        .ok_or_else(|| AppError::Internal(format!("no host in inbox URL {inbox_url}")))?;
    let _: i64 = redis::cmd("SADD")
        .arg(queue_key(id))
        .arg(host)
        .query_async(redis)
        .await?;
    crate::app::workers::perform_in(
        redis,
        crate::app::workers::update_account_reach(),
        DEBOUNCE_DELAY_SECONDS,
        vec![serde_json::Value::from(id)],
    )
    .await?;
    Ok(())
}

/// `account.reach_filter&.destroy` (and `where(account_id:).delete_all`).
pub async fn destroy_for(pool: &PgPool, account_id: i64) -> AppResult<()> {
    sqlx::query("DELETE FROM account_reach_filters WHERE account_id = $1")
        .bind(account_id)
        .execute(pool)
        .await?;
    Ok(())
}

impl AccountReachFilter {
    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Option<Self>> {
        let row = sqlx::query_as::<_, Row>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM account_reach_filters WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?;
        row.map(Self::try_from)
            .transpose()
            .map_err(serializer_error)
    }

    /// `account.reach_filter`.
    pub async fn for_account(pool: &PgPool, account_id: i64) -> AppResult<Option<Self>> {
        let row = sqlx::query_as::<_, Row>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM account_reach_filters WHERE account_id = $1"
        )))
        .bind(account_id)
        .fetch_optional(pool)
        .await?;
        row.map(Self::try_from)
            .transpose()
            .map_err(serializer_error)
    }

    async fn reload(&mut self, pool: &PgPool) -> AppResult<()> {
        *self = Self::find(pool, self.id).await?.ok_or(AppError::NotFound)?;
        Ok(())
    }

    async fn save(&self, pool: &PgPool) -> AppResult<()> {
        sqlx::query(
            "UPDATE account_reach_filters SET bloom_filter = $2, saturated = $3, \
             updated_at = now() WHERE id = $1",
        )
        .bind(self.id)
        .bind(dump_bloom_filters(&self.bloom_filters))
        .bind(self.saturated)
        .execute(pool)
        .await?;
        Ok(())
    }

    fn threshold(&self, next_filter_class: usize) -> f64 {
        let last = self.bloom_filters.last().expect("a filter");
        let rate = if next_filter_class >= BLOOM_FILTER_TARGET_CAPACITIES.len() {
            TARGET_SATURATION_FALSE_POSITIVE_RATE
        } else {
            TARGET_FALSE_POSITIVE_RATE
        };
        rate.powf(1.0 / f64::from(last.k())) * f64::from(last.m())
    }

    fn new_filter(capacity: i64) -> BloomFit {
        BloomFit::new(capacity, TARGET_FALSE_POSITIVE_RATE).expect("valid capacity and rate")
    }

    /// `add`: each host goes into the newest filter; once that one has set enough bits for its
    /// false positive rate, a larger filter follows, and past the largest the reach filter is
    /// saturated. Returns whether it became saturated, which `update!` saves right away.
    pub fn add(&mut self, hosts: &[String]) -> bool {
        if self.saturated || hosts.is_empty() {
            return false;
        }
        if self.bloom_filters.is_empty() {
            self.bloom_filters
                .push(Self::new_filter(BLOOM_FILTER_TARGET_CAPACITIES[0]));
        }
        let mut next_filter_class = self.bloom_filters.len();
        let mut threshold = self.threshold(next_filter_class);

        for host in hosts {
            if self.include(host) {
                continue;
            }
            let key = format!("{}:{host}", self.salt);
            let last = self.bloom_filters.last_mut().expect("a filter");
            last.add(&key);
            if (last.set_bits() as f64) < threshold {
                continue;
            }
            if next_filter_class < BLOOM_FILTER_TARGET_CAPACITIES.len() {
                self.bloom_filters.push(Self::new_filter(
                    BLOOM_FILTER_TARGET_CAPACITIES[next_filter_class],
                ));
                next_filter_class = self.bloom_filters.len();
                threshold = self.threshold(next_filter_class);
            } else {
                self.saturated = true;
                self.bloom_filters.clear();
                return true;
            }
        }
        false
    }

    pub fn include(&self, host: &str) -> bool {
        if self.saturated {
            return true;
        }
        let key = format!("{}:{host}", self.salt);
        self.bloom_filters.iter().any(|filter| filter.include(&key))
    }

    /// `process_queued_additions!`: adds the queued hosts in batches, then saves.
    pub async fn process_queued_additions(
        &mut self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
    ) -> AppResult<()> {
        self.reload(pool).await?;
        loop {
            let hosts: Vec<String> = redis::cmd("SPOP")
                .arg(queue_key(self.id))
                .arg(BATCH_SIZE)
                .query_async(redis)
                .await?;
            if hosts.is_empty() {
                break;
            }
            if self.add(&hosts) {
                self.save(pool).await?;
            }
        }
        self.save(pool).await
    }

    /// `filter_inboxes`: the inboxes of servers that may know the account. Queued hosts are added
    /// first; a saturated filter keeps every inbox, an empty one none, and an inbox whose URL does
    /// not parse is kept.
    pub async fn filter_inboxes(
        &mut self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        inboxes: Vec<String>,
    ) -> AppResult<Vec<String>> {
        if self.saturated {
            return Ok(inboxes);
        }
        self.process_queued_additions_with_lock(pool, redis).await?;
        if self.saturated {
            return Ok(inboxes);
        }
        if self.bloom_filters.iter().all(BloomFit::is_empty) {
            return Ok(Vec::new());
        }
        Ok(inboxes
            .into_iter()
            .filter(|url| match normalized_host(url) {
                Ok(host) => self.include(host.as_deref().unwrap_or_default()),
                Err(_) => true,
            })
            .collect())
    }

    async fn process_queued_additions_with_lock(
        &mut self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
    ) -> AppResult<()> {
        let mut lock_redis = redis.clone();
        let outcome = lockable::with_redis_lock(
            &mut lock_redis,
            &lock_name(self.id),
            LOCK_AUTORELEASE,
            true,
            crate::vendor::secure_random::uuid(),
            || self.process_queued_additions(pool, redis),
        )
        .await
        .map_err(lock_error)?;
        outcome.unwrap_or(Ok(()))
    }
}

/// `UpdateAccountReachWorker#perform`, under the same lock as `filter_inboxes`.
pub async fn update_account_reach(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    account_reach_filter_id: i64,
) -> AppResult<()> {
    let mut lock_redis = redis.clone();
    let outcome = lockable::with_redis_lock(
        &mut lock_redis,
        &lock_name(account_reach_filter_id),
        LOCK_AUTORELEASE,
        true,
        crate::vendor::secure_random::uuid(),
        || async {
            match AccountReachFilter::find(pool, account_reach_filter_id).await? {
                Some(mut filter) => filter.process_queued_additions(pool, redis).await,
                None => Ok(()),
            }
        },
    )
    .await
    .map_err(lock_error)?;
    outcome.unwrap_or(Ok(()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filter() -> AccountReachFilter {
        AccountReachFilter {
            id: 1,
            account_id: 1,
            salt: "abcd".to_owned(),
            saturated: false,
            bloom_filters: Vec::new(),
        }
    }

    #[test]
    fn added_hosts_are_included_and_survive_the_serializer() {
        let mut reach = filter();
        assert!(!reach.add(&["remote.example".to_owned()]));
        assert!(reach.include("remote.example"));
        assert!(!reach.include("other.example"));
        let dumped = dump_bloom_filters(&reach.bloom_filters).unwrap();
        assert_eq!(
            load_bloom_filters(Some(&dumped)).unwrap(),
            reach.bloom_filters
        );
        assert_eq!(dump_bloom_filters(&[]), None);
        assert_eq!(load_bloom_filters(None).unwrap(), Vec::new());
    }

    #[test]
    fn a_single_legacy_filter_still_loads() {
        let single = BloomFit::new(50, TARGET_FALSE_POSITIVE_RATE).unwrap();
        let legacy = msgpack::pack(&single.marshal_dump());
        assert_eq!(load_bloom_filters(Some(&legacy)).unwrap(), vec![single]);
    }
}
