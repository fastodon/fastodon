use crate::vendor::ruby_string::is_blank;
use redis::aio::ConnectionManager;
use redis::AsyncCommands;

use crate::error::AppResult;
use crate::models::async_refresh::AsyncRefresh;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Home,
    List,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Home => "home",
            Self::List => "list",
        }
    }
}

pub fn key(kind: Kind, id: i64) -> String {
    crate::app::lib::feed_manager::key(kind.name(), id, None)
}

pub fn regeneration_key(account_id: i64) -> String {
    format!("account:{account_id}:regeneration")
}

async fn upgrade_regeneration_key(
    redis: &mut ConnectionManager,
    account_id: i64,
) -> AppResult<bool> {
    let key = regeneration_key(account_id);
    let kind: String = redis.key_type(&key).await?;
    if kind != "string" {
        return Ok(false);
    }
    let _: i64 = redis.del(&key).await?;
    AsyncRefresh::create(redis, &key, false).await?;
    Ok(true)
}

pub async fn regeneration_refresh(
    redis: &mut ConnectionManager,
    account_id: i64,
) -> AppResult<AsyncRefresh> {
    let key = regeneration_key(account_id);
    match AsyncRefresh::new(redis, &key).await {
        Ok(refresh) => Ok(refresh),
        Err(error) => {
            if upgrade_regeneration_key(redis, account_id).await? {
                AsyncRefresh::new(redis, &key).await
            } else {
                Err(error)
            }
        }
    }
}

pub async fn is_regenerating(redis: &mut ConnectionManager, account_id: i64) -> AppResult<bool> {
    Ok(regeneration_refresh(redis, account_id).await?.is_running())
}

pub async fn regeneration_in_progress(
    redis: &mut ConnectionManager,
    account_id: i64,
) -> AppResult<AsyncRefresh> {
    let key = regeneration_key(account_id);
    match AsyncRefresh::create(redis, &key, false).await {
        Ok(refresh) => Ok(refresh),
        Err(error) => {
            if upgrade_regeneration_key(redis, account_id).await? {
                AsyncRefresh::new(redis, &key).await
            } else {
                Err(error)
            }
        }
    }
}

pub async fn regeneration_finished(
    redis: &mut ConnectionManager,
    account_id: i64,
) -> AppResult<()> {
    let mut refresh = regeneration_refresh(redis, account_id).await?;
    refresh.finish(redis).await
}

pub async fn from_redis(
    redis: &mut ConnectionManager,
    kind: Kind,
    id: i64,
    limit: i64,
    max_id: Option<i64>,
    since_id: Option<i64>,
    min_id: Option<i64>,
) -> AppResult<Vec<i64>> {
    let key = key(kind, id);
    let max = max_id.map_or_else(|| "+inf".to_owned(), |value| format!("({value}"));

    let ids: Vec<i64> = if let Some(min_id) = min_id {
        redis
            .zrangebyscore_limit(&key, format!("({min_id}"), max, 0, limit as isize)
            .await?
    } else {
        let since = since_id.map_or_else(|| "-inf".to_owned(), |value| format!("({value}"));
        redis
            .zrevrangebyscore_limit(&key, max, since, 0, limit as isize)
            .await?
    };

    Ok(ids)
}

pub async fn kept_ids(pool: &sqlx::PgPool, ids: &[i64]) -> AppResult<Vec<i64>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    Ok(sqlx::query_scalar(
        "SELECT id FROM statuses WHERE deleted_at IS NULL AND id = ANY($1) ORDER BY id DESC",
    )
    .bind(ids)
    .fetch_all(pool)
    .await?)
}

pub async fn get(
    redis: &mut ConnectionManager,
    kind: Kind,
    id: i64,
    limit: &str,
    max_id: Option<&str>,
    since_id: Option<&str>,
    min_id: Option<&str>,
) -> AppResult<Vec<i64>> {
    let coerce = |value: Option<&str>| {
        value
            .filter(|value| !is_blank(value))
            .map(crate::vendor::ruby_coerce::to_i)
    };
    from_redis(
        redis,
        kind,
        id,
        crate::vendor::ruby_coerce::to_i(limit),
        coerce(max_id),
        coerce(since_id),
        coerce(min_id),
    )
    .await
}
