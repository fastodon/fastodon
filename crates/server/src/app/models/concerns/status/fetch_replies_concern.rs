use chrono::{DateTime, Duration, NaiveDateTime, Utc};
use sqlx::PgPool;

use crate::error::AppResult;
use crate::models::status::Visibility;

pub const FETCH_REPLIES_COOLDOWN_MINUTES: i64 = 15;
pub const FETCH_REPLIES_INITIAL_WAIT_MINUTES: i64 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    CreatedRecently,
    NotCreatedRecently,
    FetchedRecently,
    NotFetchedRecently,
    ShouldNotFetchReplies,
    ShouldFetchReplies,
    Unsubscribed,
}

pub fn should_fetch_replies(
    local: bool,
    visibility: i32,
    created_at: NaiveDateTime,
    fetched_replies_at: Option<NaiveDateTime>,
    now: DateTime<Utc>,
) -> bool {
    !local
        && Visibility::from_i32(visibility).is_some_and(Visibility::is_distributable)
        && created_at <= (now - Duration::minutes(FETCH_REPLIES_INITIAL_WAIT_MINUTES)).naive_utc()
        && fetched_replies_at.is_none_or(|fetched| {
            fetched <= (now - Duration::minutes(FETCH_REPLIES_COOLDOWN_MINUTES)).naive_utc()
        })
}

pub async fn ids(pool: &PgPool, scope: Scope, now: DateTime<Utc>) -> AppResult<Vec<i64>> {
    let initial = (now - Duration::minutes(FETCH_REPLIES_INITIAL_WAIT_MINUTES)).naive_utc();
    let cooldown = (now - Duration::minutes(FETCH_REPLIES_COOLDOWN_MINUTES)).naive_utc();
    let condition = match scope {
        Scope::CreatedRecently => "s.created_at >= $1",
        Scope::NotCreatedRecently => "s.created_at <= $1",
        Scope::FetchedRecently => "s.fetched_replies_at >= $2",
        Scope::NotFetchedRecently => "(s.fetched_replies_at IS NULL OR s.fetched_replies_at <= $2)",
        Scope::ShouldNotFetchReplies => {
            "((s.local = TRUE OR s.uri IS NULL) OR s.created_at >= $1 OR s.fetched_replies_at >= $2)"
        }
        Scope::ShouldFetchReplies => {
            "s.local = FALSE AND s.uri IS NOT NULL AND s.created_at <= $1 AND (s.fetched_replies_at IS NULL OR s.fetched_replies_at <= $2)"
        }
        Scope::Unsubscribed => {
            return Ok(sqlx::query_scalar(
                "SELECT DISTINCT s.id FROM statuses s JOIN accounts a ON a.id=s.account_id LEFT JOIN follows f ON f.target_account_id=a.id LEFT JOIN accounts followers_accounts ON followers_accounts.id=f.account_id WHERE s.deleted_at IS NULL AND s.local=FALSE AND s.uri IS NOT NULL AND (followers_accounts.domain IS NOT NULL OR NOT (f.created_at < s.updated_at) OR f.id IS NULL) ORDER BY s.id DESC",
            )
            .fetch_all(pool)
            .await?);
        }
    };
    Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT s.id FROM statuses s WHERE s.deleted_at IS NULL AND {condition} ORDER BY s.id DESC"
    )))
    .bind(initial)
    .bind(cooldown)
    .fetch_all(pool)
    .await?)
}
