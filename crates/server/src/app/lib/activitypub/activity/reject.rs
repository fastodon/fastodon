use redis::aio::ConnectionManager;
use serde_json::Value;
use sqlx::PgPool;

use super::Activity;
use crate::app::lib::ostatus::tag_manager::OStatusTagManager;
use crate::app::lib::tag_manager::TagManager;
use crate::error::AppResult;
use crate::models::account;
use crate::models::collection::Collection;
use crate::models::collection_item::CollectionItem;
use crate::models::follow::Follow;
use crate::models::follow_request::FollowRequest;
use crate::models::quote::Quote;
use crate::models::relay::{self, Relay};
use crate::models::status::StatusRow;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    RelayRejected(i64),
    FollowRequestRejected(i64),
    FollowUndone,
    QuoteRejected(i64),
    QuoteNotRejectable,
    FeatureRequestRejected(i64),
    FeatureRequestNotRejectable,
    MissingTarget,
    Noop,
}

pub async fn perform(
    activity: &Activity,
    pool: &PgPool,
    redis: &mut ConnectionManager,
    tag_manager: &TagManager,
    ostatus: &OStatusTagManager,
    ap_ctx: &crate::app::serializers::ap_serializer::Ctx,
) -> AppResult<Outcome> {
    if let Some(relay) = relay_follow(activity, pool).await? {
        relay.update_state(pool, relay::State::Rejected).await?;
        return Ok(Outcome::RelayRejected(relay.id));
    }

    if let Some(request_id) = activity.follow_request_from_object(pool).await? {
        if let Some(request) = FollowRequest::find(pool, request_id).await? {
            request.reject(pool, redis).await?;
        }
        return Ok(Outcome::FollowRequestRejected(request_id));
    }

    if let Some(follow_id) = activity.follow_from_object(pool).await? {
        let follow = Follow::find(pool, follow_id).await?;
        let follower = account::find(pool, follow.account_id).await?;
        let followee = account::find(pool, activity.account().id).await?;
        super::block::unfollow(pool, redis, &follower, &followee, ap_ctx).await?;
        return Ok(Outcome::FollowUndone);
    }

    if let Some(quote_id) = activity.quote_request_from_object(pool).await? {
        return reject_quote(activity, pool, quote_id).await;
    }

    if let Some(item_id) = activity.feature_request_from_object(pool).await? {
        return reject_feature_request(activity, pool, item_id).await;
    }

    match activity.object().get("type").and_then(Value::as_str) {
        Some("Follow") => {
            reject_embedded_follow(activity, pool, redis, tag_manager, ostatus, ap_ctx).await
        }
        _ => Ok(Outcome::Noop),
    }
}

async fn relay_follow(activity: &Activity, pool: &PgPool) -> AppResult<Option<Relay>> {
    let Some(uri) = activity.object_uri() else {
        return Ok(None);
    };
    Relay::find_by_follow_activity_id(pool, &uri).await
}

async fn reject_embedded_follow(
    activity: &Activity,
    pool: &PgPool,
    redis: &mut ConnectionManager,
    tag_manager: &TagManager,
    ostatus: &OStatusTagManager,
    ap_ctx: &crate::app::serializers::ap_serializer::Ctx,
) -> AppResult<Outcome> {
    let target_uri = match crate::app::helpers::json_ld_helper::value_or_id(
        activity.object().get("actor").unwrap_or(&Value::Null),
    ) {
        Some(Value::String(uri)) => Some(uri),
        _ => None,
    };

    let Some(target_id) = activity
        .account_from_uri(pool, target_uri.as_deref(), tag_manager, ostatus)
        .await?
    else {
        return Ok(Outcome::MissingTarget);
    };
    let target = account::find(pool, target_id).await?;
    if !target.is_local() {
        return Ok(Outcome::MissingTarget);
    }
    let account = account::find(pool, activity.account().id).await?;

    let rejected = match FollowRequest::find_by_pair(pool, target.id, account.id).await? {
        Some(request) => {
            request.reject(pool, redis).await?;
            Some(request.id)
        }
        None => None,
    };

    if target.is_following(pool, None, account.id).await? {
        super::block::unfollow(pool, redis, &target, &account, ap_ctx).await?;
        return Ok(Outcome::FollowUndone);
    }

    Ok(match rejected {
        Some(id) => Outcome::FollowRequestRejected(id),
        None => Outcome::Noop,
    })
}

async fn reject_quote(activity: &Activity, pool: &PgPool, quote_id: i64) -> AppResult<Outcome> {
    let Some(mut quote) = Quote::find(pool, quote_id).await? else {
        return Ok(Outcome::QuoteNotRejectable);
    };
    if quote.quoted_account_id != Some(activity.account().id) {
        return Ok(Outcome::QuoteNotRejectable);
    }
    if !StatusRow::find(pool, quote.status_id).await?.is_local() {
        return Ok(Outcome::QuoteNotRejectable);
    }

    quote.reject(pool).await?;
    Ok(Outcome::QuoteRejected(quote.id))
}

async fn reject_feature_request(
    activity: &Activity,
    pool: &PgPool,
    item_id: i64,
) -> AppResult<Outcome> {
    let mut item = CollectionItem::find(pool, item_id).await?;
    if item.account_id != Some(activity.account().id) {
        return Ok(Outcome::FeatureRequestNotRejectable);
    }
    if !Collection::find(pool, item.collection_id).await?.local {
        return Ok(Outcome::FeatureRequestNotRejectable);
    }

    item.reject(pool).await?;
    Ok(Outcome::FeatureRequestRejected(item.id))
}
