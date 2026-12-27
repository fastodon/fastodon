use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::helpers::database_helper::Database;
use crate::app::lib::feed_manager::{self, Feed, FeedStatus, HomeFilter, ListCrutch, Timeline};
use crate::app::lib::inline_renderer::Renderer;
use crate::app::services::precompute_feed_service::list_crutch;
use crate::error::AppResult;
use crate::models::follow::Follow;
use crate::models::list::List;
use crate::models::user::aggregates_reblogs_for_account;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Home,
    Tags,
    List,
}

impl Kind {
    pub const DEFAULT: Self = Self::Home;

    pub fn name(self) -> &'static str {
        match self {
            Self::Home => "home",
            Self::Tags => "tags",
            Self::List => "list",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "home" => Some(Self::Home),
            "tags" => Some(Self::Tags),
            "list" => Some(Self::List),
            _ => None,
        }
    }

    pub fn timeline_type(self) -> &'static str {
        match self {
            Self::Home | Self::Tags => "home",
            Self::List => "list",
        }
    }
}

struct Target {
    kind: Kind,
    follower_id: i64,
    list: Option<ListCrutch>,
    timeline_id: i64,
}

async fn resolve(pool: &PgPool, kind: Kind, id: i64) -> AppResult<Option<Target>> {
    match kind {
        Kind::Home | Kind::Tags => {
            let found = crate::models::account::find_id(pool, id).await?;
            Ok(found.map(|follower_id| Target {
                kind,
                follower_id,
                list: None,
                timeline_id: follower_id,
            }))
        }
        Kind::List => Ok(List::find(pool, id).await?.map(|list| Target {
            kind,
            follower_id: list.account_id,
            list: Some(list_crutch(&list)),
            timeline_id: list.id,
        })),
    }
}

async fn load_status(pool: &PgPool, status_id: i64) -> AppResult<Option<FeedStatus>> {
    Ok(feed_manager::load_statuses(pool, &[status_id])
        .await?
        .into_iter()
        .next())
}

fn timeline_for(target: &Target) -> Timeline {
    match target.kind {
        Kind::Home => Timeline::Home {
            account_id: target.follower_id,
        },
        Kind::Tags => Timeline::Tags {
            account_id: target.follower_id,
        },
        Kind::List => Timeline::List(target.list.expect("a list target carries its crutch")),
    }
}

pub fn may_notify(
    kind: Kind,
    status: &FeedStatus,
    filter_result: HomeFilter,
    update: bool,
) -> bool {
    !(kind != Kind::Home
        || status.is_reblog
        || (status.reply && status.in_reply_to_account_id != Some(status.account_id))
        || update
        || filter_result == HomeFilter::Filter)
}

pub fn should_notify(
    kind: Kind,
    status: &FeedStatus,
    filter_result: HomeFilter,
    update: bool,
    follow_notifies: bool,
) -> bool {
    may_notify(kind, status, filter_result, update) && follow_notifies
}

pub async fn perform(
    db: &Database,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    status_id: i64,
    id: i64,
    kind: Option<&str>,
    update: bool,
) -> AppResult<()> {
    let Some(kind) = Kind::from_name(kind.unwrap_or(Kind::DEFAULT.name())) else {
        return Ok(());
    };

    let Some(status) = load_status(db.writing(), status_id).await? else {
        return Ok(());
    };
    let Some(target) = resolve(db.writing(), kind, id).await? else {
        return Ok(());
    };

    let pool = db.reading();
    let filter_result = feed_manager::filter(pool, timeline_for(&target), &status).await?;

    if filter_result == HomeFilter::Keep {
        let aggregate = aggregates_reblogs_for_account(pool, target.follower_id).await?;
        feed_manager::push_to_feed(
            pool,
            redis,
            renderer,
            Feed {
                owner_account_id: target.follower_id,
                list: target.list,
            },
            &status,
            aggregate,
            update,
        )
        .await?;
    } else if update {
        let aggregate = aggregates_reblogs_for_account(pool, target.follower_id).await?;
        feed_manager::unpush_from_feed(
            redis,
            kind.timeline_type(),
            target.timeline_id,
            status.id,
            status.reblog_of_id,
            aggregate,
            true,
        )
        .await?;
    }

    if !may_notify(kind, &status, filter_result, update) {
        return Ok(());
    }

    let follow_notifies = Follow::find_by_pair(pool, target.follower_id, status.account_id)
        .await?
        .is_some_and(|follow| follow.notify);

    if follow_notifies {
        crate::app::workers::perform_async(
            redis,
            crate::app::workers::local_notification(),
            vec![
                serde_json::json!(target.follower_id),
                serde_json::json!(status.id),
                serde_json::json!("Status"),
                serde_json::json!("status"),
            ],
        )
        .await?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(is_reblog: bool, reply: bool, in_reply_to_account_id: Option<i64>) -> FeedStatus {
        FeedStatus {
            id: 1,
            account_id: 7,
            account_domain: None,
            reply,
            in_reply_to_id: None,
            in_reply_to_account_id,
            is_reblog,
            reblog: None,
            reblog_of_id: None,
            language: None,
        }
    }

    #[test]
    fn only_an_unfiltered_original_home_insert_notifies() {
        let plain = status(false, false, None);
        assert!(should_notify(
            Kind::Home,
            &plain,
            HomeFilter::Keep,
            false,
            true
        ));
        assert!(
            should_notify(Kind::Home, &plain, HomeFilter::SkipHome, false, true),
            "only :filter suppresses the notification, not :skip_home"
        );
        assert!(!should_notify(
            Kind::Home,
            &plain,
            HomeFilter::Filter,
            false,
            true
        ));
        assert!(!should_notify(
            Kind::Home,
            &plain,
            HomeFilter::Keep,
            true,
            true
        ));
        assert!(!should_notify(
            Kind::Home,
            &plain,
            HomeFilter::Keep,
            false,
            false
        ));
        assert!(!should_notify(
            Kind::List,
            &plain,
            HomeFilter::Keep,
            false,
            true
        ));
        assert!(!should_notify(
            Kind::Tags,
            &plain,
            HomeFilter::Keep,
            false,
            true
        ));
        assert!(!should_notify(
            Kind::Home,
            &status(true, false, None),
            HomeFilter::Keep,
            false,
            true
        ));
        assert!(!should_notify(
            Kind::Home,
            &status(false, true, Some(99)),
            HomeFilter::Keep,
            false,
            true
        ));
        assert!(
            should_notify(
                Kind::Home,
                &status(false, true, Some(7)),
                HomeFilter::Keep,
                false,
                true
            ),
            "a self-reply still notifies"
        );
    }

    #[test]
    fn tags_share_the_home_timeline() {
        assert_eq!(Kind::Home.timeline_type(), "home");
        assert_eq!(Kind::Tags.timeline_type(), "home");
        assert_eq!(Kind::List.timeline_type(), "list");
        assert_eq!(Kind::from_name("mentions"), None);
    }
}
