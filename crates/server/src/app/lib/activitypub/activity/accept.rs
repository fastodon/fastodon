use chrono::{DateTime, Utc};
use redis::aio::ConnectionManager;
use serde_json::Value;
use sqlx::PgPool;

use super::Activity;
use crate::app::lib::ostatus::tag_manager::OStatusTagManager;
use crate::app::lib::tag_manager::TagManager;
use crate::app::workers;
use crate::error::AppResult;
use crate::models::account;
use crate::models::collection::Collection;
use crate::models::collection_item::CollectionItem;
use crate::models::follow_request::FollowRequest;
use crate::models::quote::Quote;
use crate::models::relay::{self, Relay};
use crate::models::status::StatusRow;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    RelayAccepted(i64),
    FollowAccepted(i64),
    QuoteAccepted(i64),
    QuoteNotAcceptable,
    FeatureRequestAccepted(i64),
    FeatureRequestNotAcceptable,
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
    now: DateTime<Utc>,
) -> AppResult<Outcome> {
    if let Some(relay) = relay_follow(activity, pool).await? {
        relay.update_state(pool, relay::State::Accepted).await?;
        return Ok(Outcome::RelayAccepted(relay.id));
    }

    if let Some(request_id) = activity.follow_request_from_object(pool).await? {
        return accept_follow(pool, redis, ap_ctx, request_id).await;
    }

    if let Some(quote_id) = activity.quote_request_from_object(pool).await? {
        return accept_quote(activity, pool, redis, quote_id, now).await;
    }

    if let Some(item_id) = activity.feature_request_from_object(pool).await? {
        return accept_feature_request(activity, pool, redis, ap_ctx, item_id).await;
    }

    match activity.object().get("type").and_then(Value::as_str) {
        Some("Follow") => {
            accept_embedded_follow(activity, pool, redis, tag_manager, ostatus, ap_ctx).await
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

fn result_uri(activity: &Activity) -> Option<String> {
    let result = crate::app::helpers::json_ld_helper::first_of_value(
        activity.json().get("result").unwrap_or(&Value::Null),
    );
    match crate::app::helpers::json_ld_helper::value_or_id(&result) {
        Some(Value::String(uri)) => Some(uri),
        _ => None,
    }
}

async fn accept_embedded_follow(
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

    let Some(request) = FollowRequest::find_by_pair(pool, target.id, activity.account().id).await?
    else {
        return Ok(Outcome::Noop);
    };
    accept_follow(pool, redis, ap_ctx, request.id).await
}

async fn accept_follow(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    ap_ctx: &crate::app::serializers::ap_serializer::Ctx,
    request_id: i64,
) -> AppResult<Outcome> {
    let Some(request) = FollowRequest::find(pool, request_id).await? else {
        return Ok(Outcome::Noop);
    };
    let source = account::find(pool, request.account_id).await?;

    let is_first_follow = !sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS (SELECT 1 FROM follows \
         INNER JOIN accounts ON accounts.id = follows.account_id \
         WHERE follows.target_account_id = $1 AND accounts.domain IS NULL)",
    )
    .bind(request.target_account_id)
    .fetch_one(pool)
    .await?;

    let target_account_id = request.target_account_id;
    let (follow, deliveries) = request
        .authorize(pool, redis, source.is_local(), Some(&ap_ctx.routes.base()))
        .await?;

    if let Some((home_target, home_account)) = deliveries.merge_home {
        workers::perform_async(
            redis,
            workers::merge(),
            vec![
                serde_json::json!(home_target),
                serde_json::json!(home_account),
                serde_json::json!("home"),
            ],
        )
        .await?;
    }
    let list_args = deliveries
        .merge_lists
        .into_iter()
        .map(|list_id| {
            vec![
                serde_json::json!(target_account_id),
                serde_json::json!(list_id),
                serde_json::json!("list"),
            ]
        })
        .collect();
    workers::perform_bulk(redis, workers::merge(), list_args).await?;

    if is_first_follow {
        workers::perform_async(
            redis,
            workers::remote_account_refresh(),
            vec![serde_json::json!(target_account_id)],
        )
        .await?;
    }

    Ok(Outcome::FollowAccepted(follow.id))
}

async fn accept_quote(
    activity: &Activity,
    pool: &PgPool,
    redis: &mut ConnectionManager,
    quote_id: i64,
    now: DateTime<Utc>,
) -> AppResult<Outcome> {
    let Some(mut quote) = Quote::find(pool, quote_id).await? else {
        return Ok(Outcome::QuoteNotAcceptable);
    };
    let approval_uri = result_uri(activity);
    let account = account::find(pool, activity.account().id).await?;

    if crate::app::helpers::json_ld_helper::unsupported_uri_scheme(approval_uri.as_deref())
        || crate::app::helpers::json_ld_helper::non_matching_uri_hosts(
            approval_uri.as_deref().unwrap_or_default(),
            Some(&account.uri),
        )
        .unwrap_or(true)
        || quote.quoted_account_id != Some(account.id)
        || quote.state() != Some(crate::models::quote::State::Pending)
    {
        return Ok(Outcome::QuoteNotAcceptable);
    }
    if !StatusRow::find(pool, quote.status_id).await?.is_local() {
        return Ok(Outcome::QuoteNotAcceptable);
    }

    quote.accept(pool, redis, approval_uri.as_deref()).await?;

    workers::perform_async(
        redis,
        workers::distribution(),
        vec![
            serde_json::json!(quote.status_id),
            serde_json::json!({ "update": true }),
        ],
    )
    .await?;
    workers::perform_async(
        redis,
        workers::activitypub_status_update_distribution(),
        vec![
            serde_json::json!(quote.status_id),
            serde_json::json!({
                "updated_at": crate::vendor::ruby_datetime::time_iso8601(now.timestamp())
                    .unwrap_or_default()
            }),
        ],
    )
    .await?;

    Ok(Outcome::QuoteAccepted(quote.id))
}

async fn accept_feature_request(
    activity: &Activity,
    pool: &PgPool,
    redis: &mut ConnectionManager,
    ap_ctx: &crate::app::serializers::ap_serializer::Ctx,
    item_id: i64,
) -> AppResult<Outcome> {
    let Some(approval_uri) = result_uri(activity) else {
        return Ok(Outcome::FeatureRequestNotAcceptable);
    };
    let account = account::find(pool, activity.account().id).await?;
    if crate::app::helpers::json_ld_helper::unsupported_uri_scheme(Some(&approval_uri))
        || crate::app::helpers::json_ld_helper::non_matching_uri_hosts(
            &approval_uri,
            Some(&account.uri),
        )
        .unwrap_or(true)
    {
        return Ok(Outcome::FeatureRequestNotAcceptable);
    }

    let mut item = CollectionItem::find(pool, item_id).await?;
    item.accept(pool, &approval_uri).await?;

    let collection = Collection::find(pool, item.collection_id).await?;
    let payload =
        crate::app::services::collection_payload::add_item_json(pool, ap_ctx, &collection, &item)
            .await?;
    workers::perform_async(
        redis,
        workers::activitypub_collection_raw_distribution(),
        vec![
            serde_json::json!(payload),
            serde_json::json!(item.collection_id),
        ],
    )
    .await?;

    Ok(Outcome::FeatureRequestAccepted(item.id))
}
