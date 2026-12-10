use redis::aio::ConnectionManager;

use crate::app::helpers::database_helper::Database;
use crate::app::lib::feed_manager;
use crate::app::services::precompute_feed_service::list_crutch;
use crate::error::AppResult;
use crate::models::feed;
use crate::models::list::List;
use crate::models::user::aggregates_reblogs_for_account;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Home,
    List,
}

impl Target {
    pub const DEFAULT: Self = Self::Home;

    pub fn name(self) -> &'static str {
        match self {
            Self::Home => "home",
            Self::List => "list",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "home" => Some(Self::Home),
            "list" => Some(Self::List),
            _ => None,
        }
    }
}

pub async fn perform(
    db: &Database,
    redis: &mut ConnectionManager,
    from_account_id: i64,
    into_id: i64,
    target: Option<&str>,
) -> AppResult<()> {
    if crate::models::account::find_id(db.writing(), from_account_id)
        .await?
        .is_none()
    {
        return Ok(());
    }

    match Target::from_name(target.unwrap_or(Target::DEFAULT.name())) {
        Some(Target::Home) => merge_into_home(db, redis, from_account_id, into_id).await,
        Some(Target::List) => merge_into_list(db, redis, from_account_id, into_id).await,
        None => Ok(()),
    }
}

async fn merge_into_home(
    db: &Database,
    redis: &mut ConnectionManager,
    from_account_id: i64,
    into_account_id: i64,
) -> AppResult<()> {
    if crate::models::account::find_id(db.writing(), into_account_id)
        .await?
        .is_none()
    {
        return Ok(());
    }

    let aggregate = aggregates_reblogs_for_account(db.reading(), into_account_id).await?;
    let merged = feed_manager::merge_into_home(
        db.reading(),
        redis,
        from_account_id,
        into_account_id,
        aggregate,
    )
    .await;

    feed::regeneration_finished(redis, into_account_id).await?;
    merged
}

async fn merge_into_list(
    db: &Database,
    redis: &mut ConnectionManager,
    from_account_id: i64,
    into_list_id: i64,
) -> AppResult<()> {
    let Some(list) = List::find(db.writing(), into_list_id).await? else {
        return Ok(());
    };

    let aggregate = aggregates_reblogs_for_account(db.reading(), list.account_id).await?;
    feed_manager::merge_into_list(
        db.reading(),
        redis,
        from_account_id,
        list_crutch(&list),
        list.account_id,
        aggregate,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_target_defaults_to_home_and_only_names_two_timelines() {
        assert_eq!(Target::from_name("home"), Some(Target::Home));
        assert_eq!(Target::from_name("list"), Some(Target::List));
        assert_eq!(Target::from_name("tag"), None);
        assert_eq!(Target::DEFAULT, Target::Home);
    }
}
