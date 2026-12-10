use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::services::follow_service::{self, Migration, Options, Outcome};
use crate::config::MastodonConfig;
use crate::error::AppResult;
use crate::models::account::AccountRow;
use crate::models::follow::Follow;
use crate::models::follow_request::FollowRequest;

pub struct Payloads<'a> {
    pub migrated_follow_delivery: &'a (dyn Fn(&FollowRequest) -> String + Send + Sync),
    pub undo_follow: &'a (dyn Fn(i64) -> String + Send + Sync),
    pub reject_follow_from_unfollow: &'a (dyn Fn(i64) -> String + Send + Sync),
}

#[derive(Clone, Copy)]
pub struct FollowMove<'a> {
    pub follower: &'a AccountRow,
    pub old_target: &'a AccountRow,
    pub new_target: &'a AccountRow,
}

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    config: &MastodonConfig,
    accounts: FollowMove<'_>,
    bypass_locked: bool,
    root_url: Option<&str>,
    payloads: &Payloads<'_>,
) -> AppResult<Outcome> {
    let FollowMove {
        follower: source,
        old_target,
        new_target,
    } = accounts;
    let original_follow = Follow::find_by_pair(pool, source.id, old_target.id).await?;

    let options = Options {
        reblogs: original_follow.as_ref().map(|follow| follow.show_reblogs),
        notify: original_follow.as_ref().map(|follow| follow.notify),
        languages: original_follow
            .as_ref()
            .and_then(|follow| follow.languages.clone()),
        bypass_locked,
        bypass_limit: true,
        with_rate_limit: false,
        root_url: root_url.map(str::to_owned),
        reference: None,
    };

    let migration = Migration {
        old_target,
        original_follow_id: original_follow.as_ref().map(|follow| follow.id),
        migrated_follow_delivery: payloads.migrated_follow_delivery,
        undo_follow: payloads.undo_follow,
        reject_follow_from_unfollow: payloads.reject_follow_from_unfollow,
    };

    follow_service::call_with(
        pool,
        redis,
        config,
        source,
        Some(new_target),
        &options,
        follow_service::Delivery::Migration(&migration),
    )
    .await
}
