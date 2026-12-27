use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::lib::feed_manager;
use crate::app::services::activitypub_context::Context;
use crate::app::services::update_media_attachments_permissions_service as media_permissions;
use crate::app::workers;
use crate::error::AppResult;
use crate::models::account::AccountRow;
use crate::models::concerns::attachmentable::Storage;
use crate::models::follow::Follow;
use crate::models::media_attachment::MediaAttachmentRow;
use crate::models::user::aggregates_reblogs_for_account;

const BATCH_SIZE: i64 = 1_000;

const DELIVERY_BULK_LIMIT: usize = 1_000;

/// What the federated activities are built with.
pub struct Payloads<'a> {
    pub renderer: &'a crate::app::lib::inline_renderer::Renderer,
    pub context: &'a crate::app::serializers::ap_hydrate::PayloadContext<'a>,
    pub local_domain: &'a str,
}

pub async fn call(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    account: &AccountRow,
    payloads: &Payloads<'_>,
    signed_in_since: chrono::NaiveDateTime,
) -> AppResult<()> {
    if !account.decision(false).is_suspended() {
        return Ok(());
    }

    let pool = context.pool;
    let redis = &mut *context.redis;
    reject_remote_follows(pool, redis, account, payloads).await?;
    distribute_update_actor(pool, redis, account, payloads).await?;
    unmerge_from_home_timelines(pool, redis, account, signed_in_since).await?;
    unmerge_from_list_timelines(pool, redis, account, signed_in_since).await?;
    privatize_media_attachments(pool, redis, storage, account, context.s3_permissions).await?;
    remove_from_trends(pool, account).await
}

async fn reject_remote_follows(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    account: &AccountRow,
    payloads: &Payloads<'_>,
) -> AppResult<()> {
    if account.is_local()
        || !account.is_activitypub()
        || account.decision(false).suspension_origin_remote()
    {
        return Ok(());
    }

    let follows = Follow::recent_for_account(pool, account.id).await?;

    for chunk in follows.chunks(BATCH_SIZE as usize) {
        let target_ids: Vec<i64> = chunk
            .iter()
            .map(|follow| follow.target_account_id)
            .collect();
        let targets = crate::models::account::find_many(pool, &target_ids).await?;
        let args: Vec<Vec<serde_json::Value>> = chunk
            .iter()
            .zip(&targets)
            .map(|(follow, target)| {
                // `serialize_payload(follow, ActivityPub::RejectFollowSerializer).to_json`.
                let payload = crate::app::serializers::ap_hydrate::relation_payload(
                    &payloads.renderer.ctx,
                    account,
                    target,
                    follow.id,
                    follow.uri.clone(),
                    crate::app::serializers::ap_serializer::reject_follow,
                );
                vec![
                    serde_json::json!(payload),
                    serde_json::json!(follow.target_account_id),
                    serde_json::json!(account.inbox_url),
                ]
            })
            .collect();
        workers::perform_bulk(redis, workers::activitypub_delivery(), args).await?;

        for follow in chunk {
            follow.destroy(pool, redis).await?;
        }
    }

    Ok(())
}

pub async fn distribute_update_actor(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    account: &AccountRow,
    payloads: &Payloads<'_>,
) -> AppResult<()> {
    if !account.is_local() {
        return Ok(());
    }

    let inboxes = crate::app::lib::account_reach_finder::find_inboxes(pool, account.id).await?;
    // `serialize_payload(@account, ActivityPub::UpdateActorSerializer, signer: @account)`.
    let update = crate::app::serializers::ap_hydrate::update_actor(
        pool,
        redis,
        payloads.renderer,
        account,
        payloads.local_domain,
    )
    .await?;
    let payload = crate::app::serializers::ap_hydrate::sign(
        pool,
        payloads.renderer,
        payloads.context,
        &update,
        account,
        true,
        None,
    )
    .await?;

    for chunk in inboxes.chunks(DELIVERY_BULK_LIMIT) {
        let args: Vec<Vec<serde_json::Value>> = chunk
            .iter()
            .map(|inbox_url| {
                vec![
                    serde_json::json!(payload),
                    serde_json::json!(account.id),
                    serde_json::json!(inbox_url),
                ]
            })
            .collect();
        workers::perform_bulk(redis, workers::activitypub_delivery(), args).await?;
    }

    Ok(())
}

pub async fn unmerge_from_home_timelines(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    account: &AccountRow,
    signed_in_since: chrono::NaiveDateTime,
) -> AppResult<()> {
    for follower_id in account
        .followers_for_local_distribution(pool, signed_in_since)
        .await?
    {
        let aggregate = aggregates_reblogs_for_account(pool, follower_id).await?;
        feed_manager::unmerge_from_feed(pool, redis, "home", follower_id, account.id, aggregate)
            .await?;
    }
    Ok(())
}

pub async fn unmerge_from_list_timelines(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    account: &AccountRow,
    signed_in_since: chrono::NaiveDateTime,
) -> AppResult<()> {
    for list_id in account
        .lists_for_local_distribution(pool, signed_in_since)
        .await?
    {
        let Some(list) = crate::models::list::List::find(pool, list_id).await? else {
            continue;
        };
        let aggregate = aggregates_reblogs_for_account(pool, list.account_id).await?;
        feed_manager::unmerge_from_feed(pool, redis, "list", list.id, account.id, aggregate)
            .await?;
    }
    Ok(())
}

pub async fn account_media_attachments(
    pool: &PgPool,
    account_id: i64,
) -> AppResult<Vec<MediaAttachmentRow>> {
    Ok(
        sqlx::query_as::<_, MediaAttachmentRow>(sqlx::AssertSqlSafe(format!(
            "SELECT {} FROM media_attachments WHERE account_id = $1 ORDER BY id ASC",
            crate::models::media_attachment::COLUMNS
        )))
        .bind(account_id)
        .fetch_all(pool)
        .await?,
    )
}

async fn privatize_media_attachments(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    storage: &Storage<'_>,
    account: &AccountRow,
    s3_permissions: &str,
) -> AppResult<()> {
    let attachments = account_media_attachments(pool, account.id).await?;
    media_permissions::call(
        redis,
        storage,
        &attachments,
        media_permissions::Direction::Private,
        s3_permissions,
    )
    .await
}

async fn remove_from_trends(pool: &PgPool, account: &AccountRow) -> AppResult<()> {
    sqlx::query("DELETE FROM status_trends WHERE account_id = $1")
        .bind(account.id)
        .execute(pool)
        .await?;
    Ok(())
}
