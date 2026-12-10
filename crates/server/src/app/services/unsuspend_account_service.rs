use crate::app::lib::feed_manager;
use crate::app::services::activitypub_context::Context;
use crate::app::services::resolve_account_service;
use crate::app::services::suspend_account_service::{self, Payloads};
use crate::app::services::update_media_attachments_permissions_service as media_permissions;
use crate::error::AppResult;
use crate::models::account::AccountRow;
use crate::models::concerns::attachmentable::Storage;
use crate::models::user::aggregates_reblogs_for_account;

pub async fn call(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    account: &AccountRow,
    payloads: &Payloads<'_>,
    signed_in_since: chrono::NaiveDateTime,
) -> AppResult<()> {
    let Some(account) = refresh_remote_account(context, storage, account).await? else {
        return Ok(());
    };

    if account.decision(false).is_suspended() {
        return Ok(());
    }

    merge_into_home_timelines(context, &account, signed_in_since).await?;
    merge_into_list_timelines(context, &account, signed_in_since).await?;
    publish_media_attachments(context, storage, &account).await?;

    let mut redis = context.redis.clone();
    suspend_account_service::distribute_update_actor(context.pool, &mut redis, &account, payloads)
        .await
}

async fn refresh_remote_account(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    account: &AccountRow,
) -> AppResult<Option<AccountRow>> {
    if account.is_local() {
        return Ok(Some(account.clone()));
    }

    sqlx::query(
        "UPDATE accounts SET last_webfingered_at = NULL, \
         updated_at = (now() AT TIME ZONE 'UTC') \
         WHERE id = $1 AND last_webfingered_at IS NOT NULL",
    )
    .bind(account.id)
    .execute(context.pool)
    .await?;

    let mut refreshed = account.clone();
    refreshed.last_webfingered_at = None;

    Ok(resolve_account_service::call(
        context,
        storage,
        refreshed,
        &resolve_account_service::Options::default(),
    )
    .await?
    .unwrap_or(None))
}

async fn merge_into_home_timelines(
    context: &mut Context<'_>,
    account: &AccountRow,
    signed_in_since: chrono::NaiveDateTime,
) -> AppResult<()> {
    for follower_id in account
        .followers_for_local_distribution(context.pool, signed_in_since)
        .await?
    {
        let aggregate = aggregates_reblogs_for_account(context.pool, follower_id).await?;
        feed_manager::merge_into_home(
            context.pool,
            context.redis,
            account.id,
            follower_id,
            aggregate,
        )
        .await?;
    }
    Ok(())
}

async fn merge_into_list_timelines(
    context: &mut Context<'_>,
    account: &AccountRow,
    signed_in_since: chrono::NaiveDateTime,
) -> AppResult<()> {
    for list_id in account
        .lists_for_local_distribution(context.pool, signed_in_since)
        .await?
    {
        let Some(list) = crate::models::list::List::find(context.pool, list_id).await? else {
            continue;
        };
        let owner_id = list.account_id;
        let crutch = crate::app::services::precompute_feed_service::list_crutch(&list);
        let aggregate = aggregates_reblogs_for_account(context.pool, owner_id).await?;
        feed_manager::merge_into_list(
            context.pool,
            context.redis,
            account.id,
            crutch,
            owner_id,
            aggregate,
        )
        .await?;
    }
    Ok(())
}

async fn publish_media_attachments(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    account: &AccountRow,
) -> AppResult<()> {
    let attachments =
        suspend_account_service::account_media_attachments(context.pool, account.id).await?;
    let mut redis = context.redis.clone();
    media_permissions::call(
        &mut redis,
        storage,
        &attachments,
        media_permissions::Direction::Public,
        context.s3_permissions,
        context.cache_buster_enabled,
    )
    .await
}
