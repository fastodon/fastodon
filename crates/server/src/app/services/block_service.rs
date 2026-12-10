use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::services::unblock_service::delivers_to;
use crate::app::services::{
    delete_collection_item_service, reject_follow_service, revoke_collection_item_service,
    unfollow_service,
};
use crate::app::workers;
use crate::error::AppResult;
use crate::models::account::AccountRow;
use crate::models::block::Block;
use crate::models::collection_item::CollectionItem;

pub async fn curated_collection_items(
    pool: &PgPool,
    owner_account_id: i64,
    member_account_id: i64,
) -> AppResult<Vec<CollectionItem>> {
    let columns = crate::models::collection_item::COLUMNS
        .split(", ")
        .map(|column| format!("collection_items.{column}"))
        .collect::<Vec<_>>()
        .join(", ");

    Ok(
        sqlx::query_as::<_, CollectionItem>(sqlx::AssertSqlSafe(format!(
            "SELECT {columns} FROM collection_items \
         JOIN collections ON collections.id = collection_items.collection_id \
         WHERE collections.account_id = $1 AND collection_items.account_id = $2 \
         ORDER BY collection_items.id ASC"
        )))
        .bind(owner_account_id)
        .bind(member_account_id)
        .fetch_all(pool)
        .await?,
    )
}

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    account: &AccountRow,
    target: &AccountRow,
    renderer: &crate::app::lib::inline_renderer::Renderer,
    payload_context: &crate::app::serializers::ap_hydrate::PayloadContext<'_>,
    root_url: Option<&str>,
) -> AppResult<Option<Block>> {
    if account.id == target.id {
        return Ok(None);
    }

    if account.is_following(pool, None, target.id).await? {
        let undo = |id| {
            relation_payload(
                renderer,
                account,
                target,
                id,
                crate::app::serializers::ap_serializer::undo_follow,
            )
        };
        let reject = |id| {
            relation_payload(
                renderer,
                account,
                target,
                id,
                crate::app::serializers::ap_serializer::reject_follow,
            )
        };
        unfollow_service::call(pool, redis, account, target, false, undo, reject).await?;
    }
    if target.is_following(pool, None, account.id).await? {
        let undo = |id| {
            relation_payload(
                renderer,
                target,
                account,
                id,
                crate::app::serializers::ap_serializer::undo_follow,
            )
        };
        let reject = |id| {
            relation_payload(
                renderer,
                target,
                account,
                id,
                crate::app::serializers::ap_serializer::reject_follow,
            )
        };
        unfollow_service::call(pool, redis, target, account, false, undo, reject).await?;
    }
    if crate::models::follow_request::FollowRequest::exists_for_pair(pool, target.id, account.id)
        .await?
    {
        reject_follow_service::call(pool, redis, target, account, |request| {
            crate::app::serializers::ap_hydrate::relation_payload(
                &renderer.ctx,
                target,
                account,
                request.id,
                request.uri.clone(),
                crate::app::serializers::ap_serializer::reject_follow,
            )
        })
        .await?;
    }

    for mut item in curated_collection_items(pool, target.id, account.id).await? {
        let collection =
            crate::models::collection::Collection::find(pool, item.collection_id).await?;
        let (doc, signer) = crate::app::services::collection_payload::delete_feature_authorization(
            pool,
            &renderer.ctx,
            &collection,
            &item,
        )
        .await?;
        let payload = crate::app::serializers::ap_hydrate::sign(
            pool,
            renderer,
            payload_context,
            &doc,
            &signer,
            true,
            None,
        )
        .await?;
        revoke_collection_item_service::call(pool, redis, &mut item, |_| payload).await?;
    }
    for mut item in curated_collection_items(pool, account.id, target.id).await? {
        let collection =
            crate::models::collection::Collection::find(pool, item.collection_id).await?;
        let payload = crate::app::services::collection_payload::remove_item_json(
            pool,
            &renderer.ctx,
            &collection,
            &item,
        )
        .await?;
        delete_collection_item_service::call(pool, redis, &mut item, false, |_| payload).await?;
    }

    sqlx::query(
        "DELETE FROM notification_permissions WHERE account_id = $1 AND from_account_id = $2",
    )
    .bind(account.id)
    .bind(target.id)
    .execute(pool)
    .await?;

    let block = account
        .block(pool, redis, target.id, None, root_url)
        .await?;
    // Blocking a relay's actor opts the account out of that relay. Upstream upserts the
    // preference in the block's transaction; here it follows the committed block.
    if let Some(relay_id) = crate::models::relay::Relay::id_for_actor(pool, target.id).await? {
        crate::models::relay_preference::upsert(pool, account.id, &[relay_id], false).await?;
    }

    workers::perform_async(
        redis,
        workers::block(),
        vec![serde_json::json!(account.id), serde_json::json!(target.id)],
    )
    .await?;

    if delivers_to(target) {
        let payload = relation_payload(
            renderer,
            account,
            target,
            block.id,
            crate::app::serializers::ap_serializer::block,
        );
        workers::perform_async(
            redis,
            workers::activitypub_delivery(),
            vec![
                serde_json::json!(payload),
                serde_json::json!(block.account_id),
                serde_json::json!(target.inbox_url),
            ],
        )
        .await?;
    }

    Ok(Some(block))
}

fn relation_payload(
    renderer: &crate::app::lib::inline_renderer::Renderer,
    account: &AccountRow,
    target: &AccountRow,
    id: i64,
    serializer: fn(
        &crate::app::serializers::ap_serializer::Ctx,
        &crate::app::serializers::ap_serializer::Relation,
    ) -> crate::app::serializers::ap_serializer::Doc,
) -> String {
    crate::app::serializers::ap_hydrate::relation_payload(
        &renderer.ctx,
        account,
        target,
        id,
        None,
        serializer,
    )
}
