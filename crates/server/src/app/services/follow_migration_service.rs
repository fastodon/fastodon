use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::services::follow_service::{self, Migration, Options, Outcome};
use crate::config::MastodonConfig;
use crate::error::AppResult;
use crate::models::account::AccountRow;
use crate::models::follow::Follow;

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
    ctx: &crate::app::serializers::ap_serializer::Ctx,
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
    };

    follow_service::call_with(
        pool,
        redis,
        config,
        source,
        Some(new_target),
        &options,
        Some(&migration),
        ctx,
    )
    .await
}
