use crate::vendor::ruby_string::is_blank;
use chrono::NaiveDateTime;
use sqlx::PgPool;

use crate::error::AppResult;

const KILL_PAYLOAD: &str = r#"{"event":"kill"}"#;

pub async fn expired_ids_at(pool: &PgPool, now: NaiveDateTime) -> Result<Vec<i64>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT id FROM oauth_access_tokens \
         WHERE expires_in IS NOT NULL \
         AND created_at + MAKE_INTERVAL(secs => expires_in) < $1",
    )
    .bind(now)
    .fetch_all(pool)
    .await
}

pub async fn not_revoked_ids(pool: &PgPool) -> Result<Vec<i64>, sqlx::Error> {
    sqlx::query_scalar("SELECT id FROM oauth_access_tokens WHERE revoked_at IS NULL")
        .fetch_all(pool)
        .await
}

pub async fn revoked_ids(pool: &PgPool, now: NaiveDateTime) -> Result<Vec<i64>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT id FROM oauth_access_tokens \
         WHERE revoked_at IS NOT NULL AND revoked_at < $1",
    )
    .bind(now)
    .fetch_all(pool)
    .await
}

pub async fn publish_kill(
    redis: &mut redis::aio::ConnectionManager,
    id: i64,
) -> Result<(), redis::RedisError> {
    redis::cmd("PUBLISH")
        .arg(format!("timeline:access_token:{id}"))
        .arg(KILL_PAYLOAD)
        .query_async::<i64>(redis)
        .await?;
    Ok(())
}

pub async fn publish_kills(
    redis: &mut redis::aio::ConnectionManager,
    ids: &[i64],
) -> Result<(), redis::RedisError> {
    if ids.is_empty() {
        return Ok(());
    }
    let mut pipeline = redis::pipe();
    for id in ids {
        pipeline
            .cmd("PUBLISH")
            .arg(format!("timeline:access_token:{id}"))
            .arg(KILL_PAYLOAD)
            .ignore();
    }
    pipeline.query_async::<()>(redis).await
}

#[derive(Debug, Clone, Copy)]
pub enum CreatedAt {
    Now,
    UtcNow,
    At(NaiveDateTime),
}

#[derive(Debug, Clone)]
pub struct NewAccessToken<'a> {
    pub application_id: Option<i64>,
    pub resource_owner_id: Option<i64>,
    pub refresh_token: Option<String>,
    pub scopes: &'a str,
    pub expires_in: Option<i32>,
    pub created_at: CreatedAt,
}

/// `Doorkeeper::AccessToken.matching_token_for`: the newest token of `application_id` for
/// `resource_owner_id` with exactly `scopes` that is neither revoked nor expired, as
/// `(token, created_at)`.
pub async fn matching_token<'e>(
    executor: impl sqlx::PgExecutor<'e>,
    application_id: i64,
    resource_owner_id: Option<i64>,
    scopes: &str,
) -> Result<Option<(String, NaiveDateTime)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT token, created_at FROM oauth_access_tokens WHERE application_id=$1 \
         AND resource_owner_id IS NOT DISTINCT FROM $2 AND scopes=$3 AND revoked_at IS NULL \
         AND (expires_in IS NULL OR created_at + MAKE_INTERVAL(secs => expires_in) > NOW()) \
         ORDER BY id DESC LIMIT 1",
    )
    .bind(application_id)
    .bind(resource_owner_id)
    .bind(scopes)
    .fetch_optional(executor)
    .await
}

pub async fn create<'e>(
    executor: impl sqlx::PgExecutor<'e>,
    attributes: &NewAccessToken<'_>,
) -> Result<(i64, String), sqlx::Error> {
    let created_at = match attributes.created_at {
        CreatedAt::Now => "now()",
        CreatedAt::UtcNow => "(now() AT TIME ZONE 'UTC')",
        CreatedAt::At(_) => "$7",
    };
    let token = crate::vendor::doorkeeper::unique_token();
    let mut query = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "INSERT INTO oauth_access_tokens \
         (application_id,resource_owner_id,token,refresh_token,scopes,expires_in,created_at) \
         VALUES ($1,$2,$3,$4,$5,$6,{created_at}) RETURNING id"
    )))
    .bind(attributes.application_id)
    .bind(attributes.resource_owner_id)
    .bind(&token)
    .bind(&attributes.refresh_token)
    .bind(attributes.scopes)
    .bind(attributes.expires_in);
    if let CreatedAt::At(at) = attributes.created_at {
        query = query.bind(at);
    }
    let id = query.fetch_one(executor).await?;
    Ok((id, token))
}

pub async fn revoke(
    pool: &PgPool,
    redis: &mut redis::aio::ConnectionManager,
    id: i64,
    now: NaiveDateTime,
) -> AppResult<bool> {
    let updated = sqlx::query("UPDATE oauth_access_tokens SET revoked_at=$2 WHERE id=$1")
        .bind(id)
        .bind(now)
        .execute(pool)
        .await?
        .rows_affected()
        != 0;
    if updated {
        publish_kill(redis, id).await?;
    }
    Ok(updated)
}

pub async fn update_last_used(
    pool: &PgPool,
    redis: &mut redis::aio::ConnectionManager,
    id: i64,
    now: NaiveDateTime,
    remote_ip: &str,
) -> AppResult<bool> {
    let revoked: Option<bool> = sqlx::query_scalar(
        "UPDATE oauth_access_tokens \
         SET last_used_at=$2,last_used_ip=$3::inet \
         WHERE id=$1 RETURNING revoked_at IS NOT NULL",
    )
    .bind(id)
    .bind(now)
    .bind(Some(remote_ip).filter(|value| !is_blank(value)))
    .fetch_optional(pool)
    .await?;
    if revoked == Some(true) {
        publish_kill(redis, id).await?;
    }
    Ok(revoked.is_some())
}

pub async fn destroy(
    pool: &PgPool,
    redis: &mut redis::aio::ConnectionManager,
    id: i64,
) -> AppResult<bool> {
    let deleted: Option<i64> =
        sqlx::query_scalar("DELETE FROM oauth_access_tokens WHERE id=$1 RETURNING id")
            .bind(id)
            .fetch_optional(pool)
            .await?;
    if deleted.is_some() {
        publish_kill(redis, id).await?;
    }
    Ok(deleted.is_some())
}
