use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::lib::feed_manager::{self, ListCrutch, MAX_ITEMS};
use crate::error::AppResult;
use crate::models::feed;
use crate::models::list::{List, RepliesPolicy};
use crate::models::user::aggregates_reblogs_for_account;

pub fn list_crutch(list: &List) -> ListCrutch {
    let policy = list.replies_policy();
    ListCrutch {
        id: list.id,
        show_followed: policy == Some(RepliesPolicy::Followed),
        show_list: policy == Some(RepliesPolicy::List),
    }
}

async fn skip_timeline(
    redis: &mut ConnectionManager,
    skip_filled_timelines: bool,
    timeline_type: &str,
    id: i64,
) -> AppResult<bool> {
    if !skip_filled_timelines {
        return Ok(false);
    }
    let size = feed_manager::timeline_size(redis, timeline_type, id, None).await? as isize;
    Ok(size * 2 > MAX_ITEMS)
}

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    account_id: i64,
    skip_filled_timelines: bool,
) -> AppResult<()> {
    let result = populate(pool, redis, account_id, skip_filled_timelines).await;
    feed::regeneration_finished(redis, account_id).await?;
    result
}

async fn populate(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    account_id: i64,
    skip_filled_timelines: bool,
) -> AppResult<()> {
    let aggregate = aggregates_reblogs_for_account(pool, account_id).await?;

    if !skip_timeline(redis, skip_filled_timelines, "home", account_id).await? {
        feed_manager::populate_home(pool, redis, account_id, aggregate).await?;
    }

    for list in List::for_account(pool, account_id).await? {
        if skip_timeline(redis, skip_filled_timelines, "list", list.id).await? {
            continue;
        }
        feed_manager::populate_list(pool, redis, list_crutch(&list), list.account_id, aggregate)
            .await?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(replies_policy: i32) -> List {
        let stamp = chrono::DateTime::from_timestamp(1_700_000_000, 0)
            .unwrap()
            .naive_utc();
        List {
            id: 42,
            account_id: 7,
            title: "friends".to_owned(),
            replies_policy,
            exclusive: false,
            created_at: stamp,
            updated_at: stamp,
        }
    }

    #[test]
    fn the_crutch_reads_the_lists_replies_policy() {
        let from_list = list_crutch(&list(0));
        assert_eq!(from_list.id, 42);
        assert!(from_list.show_list);
        assert!(!from_list.show_followed);

        let followed = list_crutch(&list(1));
        assert!(followed.show_followed);
        assert!(!followed.show_list);

        let none = list_crutch(&list(2));
        assert!(!none.show_followed);
        assert!(!none.show_list);

        let unknown = list_crutch(&list(9));
        assert!(!unknown.show_list);
        assert!(!unknown.show_followed);
    }
}
