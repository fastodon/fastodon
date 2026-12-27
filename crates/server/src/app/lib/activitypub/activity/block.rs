use crate::vendor::ruby_string::is_blank;
use redis::aio::ConnectionManager;
use serde_json::Value;
use sqlx::PgPool;

use super::Activity;
use crate::app::lib::ostatus::tag_manager::OStatusTagManager;
use crate::app::lib::tag_manager::TagManager;
use crate::app::services::{reject_follow_service, unfollow_service};
use crate::app::workers;
use crate::error::AppResult;
use crate::models::block::Block;
use crate::models::follow_request::FollowRequest;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    MissingTarget,
    NonLocalTarget,
    Updated(i64),
    DeletedFirst,
    Created(i64),
}

pub async fn perform(
    activity: &Activity,
    pool: &PgPool,
    redis: &mut ConnectionManager,
    tag_manager: &TagManager,
    ostatus: &OStatusTagManager,
    ap_ctx: &crate::app::serializers::ap_serializer::Ctx,
) -> AppResult<Outcome> {
    let object_uri = activity.object_uri();
    let Some(target_id) = activity
        .account_from_uri(pool, object_uri.as_deref(), tag_manager, ostatus)
        .await?
    else {
        return Ok(Outcome::MissingTarget);
    };
    let account = activity.account();
    let target = crate::models::account::find(pool, target_id).await?;
    if !target.is_local() {
        return Ok(Outcome::NonLocalTarget);
    }
    let activity_uri = activity_id(activity.json());

    if let Some(existing) = Block::find_by_pair(pool, account.id, target.id).await? {
        if let Some(uri) = activity_uri.as_deref() {
            existing.update_uri(pool, uri).await?;
        }
        return Ok(Outcome::Updated(existing.id));
    }

    if account.is_following(pool, None, target.id).await? {
        unfollow_service::call(pool, redis, account, &target, false, ap_ctx).await?;
    }
    if target.is_following(pool, None, account.id).await? {
        unfollow_service::call(pool, redis, &target, account, false, ap_ctx).await?;
    }
    if FollowRequest::find_by_pair(pool, target.id, account.id)
        .await?
        .is_some()
    {
        reject_follow_service::call(pool, redis, &target, account, ap_ctx).await?;
    }

    if activity
        .delete_arrived_first(redis, activity_uri.as_deref().unwrap_or_default())
        .await?
    {
        return Ok(Outcome::DeletedFirst);
    }

    workers::perform_async(
        redis,
        workers::block(),
        vec![serde_json::json!(account.id), serde_json::json!(target.id)],
    )
    .await?;
    let block = Block::block(
        pool,
        redis,
        account.id,
        target.id,
        activity_uri.as_deref(),
        None,
    )
    .await?;
    Ok(Outcome::Created(block.id))
}

fn activity_id(json: &Value) -> Option<String> {
    match crate::app::helpers::json_ld_helper::value_or_id_string(json.get("id")) {
        Some(uri) if !is_blank(&uri) => Some(uri),
        _ => None,
    }
}
