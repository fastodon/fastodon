use std::collections::HashSet;

use crate::error::{AppError, AppResult};
use crate::models::status::Visibility;
use sqlx::PgPool;

#[derive(Debug, Clone)]
pub struct ReachStatus {
    pub is_reblog: bool,
    pub visibility: Visibility,
    pub in_reply_to_account_id: Option<i64>,
    pub quoted_account_id: Option<i64>,
    pub reblog_account_id: Option<i64>,
    pub in_reply_to_local_account: bool,
    pub mentioned_account_ids: Vec<i64>,
    pub reblogs_account_ids: Vec<i64>,
    pub quotes_account_ids: Vec<i64>,
    pub favourites_account_ids: Vec<i64>,
    pub replies_account_ids: Vec<i64>,
}

pub fn distributable(status: &ReachStatus) -> bool {
    status.visibility.is_distributable()
}

pub fn reached_account_ids(status: &ReachStatus, unsafe_: bool) -> Vec<Option<i64>> {
    if status.is_reblog {
        return vec![status.reblog_account_id];
    }

    let distributable = distributable(status);
    let mut arr: Vec<Option<i64>> = Vec::new();

    arr.push(if distributable {
        status.in_reply_to_account_id
    } else {
        None
    });
    arr.push(None);
    arr.push(status.quoted_account_id);
    arr.extend(status.mentioned_account_ids.iter().map(|&id| Some(id)));

    if distributable || unsafe_ {
        arr.extend(status.reblogs_account_ids.iter().map(|&id| Some(id)));
        arr.extend(status.quotes_account_ids.iter().map(|&id| Some(id)));
        arr.extend(status.favourites_account_ids.iter().map(|&id| Some(id)));
        arr.extend(status.replies_account_ids.iter().map(|&id| Some(id)));
    }

    let mut seen = HashSet::new();
    arr.into_iter()
        .flatten()
        .filter(|id| seen.insert(*id))
        .map(Some)
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FollowersScope {
    AuthorAndThread,
    None,
    Author,
}

pub fn followers_scope(status: &ReachStatus) -> FollowersScope {
    if status.in_reply_to_local_account && distributable(status) {
        FollowersScope::AuthorAndThread
    } else if matches!(status.visibility, Visibility::Direct | Visibility::Limited) {
        FollowersScope::None
    } else {
        FollowersScope::Author
    }
}

pub fn relay_included(status: &ReachStatus) -> bool {
    status.visibility == Visibility::Public
}

pub fn apply_without_suspended(unsafe_: bool) -> bool {
    !unsafe_
}

pub fn inboxes(reached: &[String], followers: &[String], relay: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    reached
        .iter()
        .chain(followers)
        .chain(relay)
        .filter(|url| seen.insert((*url).clone()))
        .cloned()
        .collect()
}

type StatusReachRow = (
    i64,
    i32,
    Option<i64>,
    Option<i64>,
    Option<i64>,
    Option<i64>,
    Option<chrono::NaiveDateTime>,
);

pub async fn load_status(pool: &PgPool, status_id: i64, unsafe_: bool) -> AppResult<ReachStatus> {
    let row: StatusReachRow = sqlx::query_as(
        "SELECT account_id,visibility,in_reply_to_account_id,in_reply_to_id,\
         reblog_of_id,(SELECT quoted_account_id FROM quotes WHERE status_id=statuses.id),\
         deleted_at FROM statuses WHERE id=$1",
    )
    .bind(status_id)
    .fetch_one(pool)
    .await?;
    let visibility = Visibility::from_i32(row.1)
        .ok_or_else(|| AppError::Validation("Invalid status visibility".to_owned()))?;
    let is_reblog = row.4.is_some();
    let reblog_account_id = match row.4 {
        Some(id) => {
            sqlx::query_scalar("SELECT account_id FROM statuses WHERE id=$1 AND deleted_at IS NULL")
                .bind(id)
                .fetch_optional(pool)
                .await?
        }
        None => None,
    };
    let in_reply_to_local_account = match row.3 {
        Some(id) => {
            sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS(SELECT 1 FROM statuses \
             JOIN accounts ON accounts.id=statuses.account_id \
             WHERE statuses.id=$1 AND statuses.deleted_at IS NULL \
               AND accounts.domain IS NULL)",
            )
            .bind(id)
            .fetch_one(pool)
            .await?
        }
        None => false,
    };
    let mentioned_account_ids =
        sqlx::query_scalar("SELECT account_id FROM mentions WHERE status_id=$1")
            .bind(status_id)
            .fetch_all(pool)
            .await?;
    let interaction = |sql: &'static str| async move {
        sqlx::query_scalar::<_, i64>(sql)
            .bind(status_id)
            .fetch_all(pool)
            .await
    };
    let (reblogs_account_ids, quotes_account_ids, favourites_account_ids, replies_account_ids) =
        if visibility.is_distributable() || unsafe_ {
            (
                sqlx::query_scalar(
                    "SELECT account_id FROM statuses WHERE reblog_of_id=$1 \
                     AND (deleted_at IS NULL OR deleted_at IS NOT DISTINCT FROM $2)",
                )
                .bind(status_id)
                .bind(row.6)
                .fetch_all(pool)
                .await?,
                interaction("SELECT account_id FROM quotes WHERE quoted_status_id=$1").await?,
                interaction("SELECT account_id FROM favourites WHERE status_id=$1").await?,
                interaction(
                    "SELECT account_id FROM statuses \
                     WHERE in_reply_to_id=$1 AND deleted_at IS NULL",
                )
                .await?,
            )
        } else {
            (Vec::new(), Vec::new(), Vec::new(), Vec::new())
        };
    Ok(ReachStatus {
        is_reblog,
        visibility,
        in_reply_to_account_id: row.2,
        quoted_account_id: row.5,
        reblog_account_id,
        in_reply_to_local_account,
        mentioned_account_ids,
        reblogs_account_ids,
        quotes_account_ids,
        favourites_account_ids,
        replies_account_ids,
    })
}

pub async fn find_inboxes(pool: &PgPool, status_id: i64, unsafe_: bool) -> AppResult<Vec<String>> {
    let status = load_status(pool, status_id, unsafe_).await?;
    let author_id: i64 = sqlx::query_scalar("SELECT account_id FROM statuses WHERE id=$1")
        .bind(status_id)
        .fetch_one(pool)
        .await?;
    let reached_ids = reached_account_ids(&status, unsafe_)
        .into_iter()
        .flatten()
        .collect::<Vec<_>>();
    let reached = account_inboxes(pool, &reached_ids, unsafe_).await?;

    let follower_ids = match followers_scope(&status) {
        FollowersScope::None => Vec::new(),
        FollowersScope::Author => {
            sqlx::query_scalar("SELECT account_id FROM follows WHERE target_account_id=$1")
                .bind(author_id)
                .fetch_all(pool)
                .await?
        }
        FollowersScope::AuthorAndThread => {
            let thread_author_id: Option<i64> = sqlx::query_scalar(
                "SELECT thread.account_id FROM statuses current \
                 JOIN statuses thread ON thread.id=current.in_reply_to_id \
                   AND thread.deleted_at IS NULL \
                 WHERE current.id=$1",
            )
            .bind(status_id)
            .fetch_optional(pool)
            .await?;
            let mut ids: Vec<i64> =
                sqlx::query_scalar("SELECT account_id FROM follows WHERE target_account_id=$1")
                    .bind(author_id)
                    .fetch_all(pool)
                    .await?;
            if let Some(thread_author_id) = thread_author_id {
                ids.extend(
                    sqlx::query_scalar::<_, i64>(
                        "SELECT follows.account_id FROM follows \
                         JOIN accounts ON accounts.id=follows.account_id \
                         WHERE follows.target_account_id=$1 AND \
                           (accounts.domain IS NULL OR accounts.domain NOT IN \
                             (SELECT domain FROM account_domain_blocks WHERE account_id=$2))",
                    )
                    .bind(thread_author_id)
                    .bind(author_id)
                    .fetch_all(pool)
                    .await?,
                );
            }
            ids
        }
    };
    let followers = account_inboxes(pool, &follower_ids, unsafe_).await?;
    let relay = if relay_included(&status) {
        crate::models::relay::Relay::inboxes_for_account(pool, author_id).await?
    } else {
        Vec::new()
    };
    Ok(inboxes(&reached, &followers, &relay))
}

async fn account_inboxes(
    pool: &PgPool,
    account_ids: &[i64],
    unsafe_: bool,
) -> AppResult<Vec<String>> {
    if account_ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut urls: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT coalesce(nullif(shared_inbox_url,''),inbox_url) \
         FROM accounts WHERE id=ANY($1) AND protocol=1 \
         AND ($2 OR (suspended_at IS NULL AND requested_deletion_at IS NULL))",
    )
    .bind(account_ids)
    .bind(unsafe_)
    .fetch_all(pool)
    .await?;
    let refs = urls.iter().map(String::as_str).collect::<Vec<_>>();
    let kept = crate::app::lib::delivery_failure_tracker::without_unavailable_from_db(pool, &refs)
        .await
        .map_err(|error| match error {
            crate::app::lib::delivery_failure_tracker::Error::Database(error) => {
                AppError::Db(error)
            }
            crate::app::lib::delivery_failure_tracker::Error::Redis(error) => {
                AppError::Redis(error)
            }
            other => AppError::Validation(other.to_string()),
        })?;
    let allowed = kept.into_iter().map(str::to_owned).collect::<HashSet<_>>();
    urls.retain(|url| allowed.contains(url.as_str()));
    Ok(urls)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inboxes_dedup_preserves_first_occurrence() {
        let reached = vec!["a".to_owned(), "b".to_owned()];
        let followers = vec!["b".to_owned(), "c".to_owned()];
        let relay = vec!["a".to_owned(), "d".to_owned()];
        assert_eq!(inboxes(&reached, &followers, &relay), ["a", "b", "c", "d"]);
    }

    #[test]
    fn without_suspended_unless_unsafe() {
        assert!(apply_without_suspended(false));
        assert!(!apply_without_suspended(true));
    }
}
