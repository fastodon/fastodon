use redis::aio::ConnectionManager;
use serde_json::Value;
use sqlx::PgPool;

use super::Activity;
use crate::app::lib::ostatus::tag_manager::OStatusTagManager;
use crate::app::lib::tag_manager::TagManager;
use crate::app::services::authorize_follow_service::{self, Options};
use crate::app::workers;
use crate::error::AppResult;
use crate::models::account::{self, AccountRow};
use crate::models::follow::{Follow, FollowAttributes};
use crate::models::follow_request::FollowRequest;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    MissingTarget,
    DeletedFirst,
    RequestUriUpdated(i64),
    Rejected,
    FastForwarded(i64),
    RequestCreated(i64),
    Authorized(i64),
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
    let target = account::find(pool, target_id).await?;
    if !target.is_local() {
        return Ok(Outcome::MissingTarget);
    }

    let activity_id = activity
        .json()
        .get("id")
        .and_then(Value::as_str)
        .map(str::to_owned);
    if activity
        .delete_arrived_first(redis, activity_id.as_deref().unwrap_or_default())
        .await?
    {
        return Ok(Outcome::DeletedFirst);
    }

    let account = account::find(pool, activity.account().id).await?;

    if let Some(mut existing) = FollowRequest::find_by_pair(pool, account.id, target.id).await? {
        existing.update_uri(pool, activity_id.as_deref()).await?;
        return Ok(Outcome::RequestUriUpdated(existing.id));
    }

    let domain_blocking = match account.domain.as_deref() {
        Some(domain) => target.is_domain_blocking(pool, None, domain).await?,
        None => false,
    };
    if target.is_blocking(pool, None, account.id).await?
        || domain_blocking
        || target.moved_to_account_id.is_some()
        || target.is_instance_actor()
    {
        reject_follow_request(redis, ap_ctx, &account, &target, activity_id.clone()).await?;
        return Ok(Outcome::Rejected);
    }

    if let Some(mut existing) = Follow::find_by_pair(pool, account.id, target.id).await? {
        existing.update_uri(pool, activity_id.as_deref()).await?;
        authorize_follow_service::call(
            pool,
            redis,
            &account,
            &target,
            &Options {
                skip_follow_request: true,
                follow_request_uri: activity_id,
            },
            ap_ctx,
        )
        .await?;
        return Ok(Outcome::FastForwarded(existing.id));
    }

    let follow_request = FollowRequest::create(
        pool,
        redis,
        account.id,
        target.id,
        &FollowAttributes {
            uri: activity_id,
            ..FollowAttributes::default()
        },
        Some(&ap_ctx.routes.base()),
    )
    .await?;

    if target.locked || account.silenced_at.is_some() {
        workers::perform_async(
            redis,
            workers::local_notification(),
            vec![
                serde_json::json!(target.id),
                serde_json::json!(follow_request.id),
                serde_json::json!("FollowRequest"),
                serde_json::json!("follow_request"),
            ],
        )
        .await?;
        return Ok(Outcome::RequestCreated(follow_request.id));
    }

    let authorized =
        authorize_follow_service::call(pool, redis, &account, &target, &Options::default(), ap_ctx)
            .await?;

    let follow_id = authorized.follow_id;
    workers::perform_async(
        redis,
        workers::local_notification(),
        vec![
            serde_json::json!(target.id),
            serde_json::json!(follow_id),
            serde_json::json!("Follow"),
            serde_json::json!("follow"),
        ],
    )
    .await?;

    Ok(Outcome::Authorized(follow_request.id))
}

async fn reject_follow_request(
    redis: &mut ConnectionManager,
    ap_ctx: &crate::app::serializers::ap_serializer::Ctx,
    account: &AccountRow,
    target: &AccountRow,
    uri: Option<String>,
) -> AppResult<()> {
    let relation = crate::app::serializers::ap_serializer::Relation {
        uri,
        id: 0,
        account: crate::app::lib::inline_renderer::account_ref(account),
        target_account: crate::app::lib::inline_renderer::account_ref(target),
    };
    let payload = crate::vendor::active_support_json::encode(
        &crate::app::serializers::ap_serializer::render(
            &crate::app::serializers::ap_serializer::reject_follow_with_id(ap_ctx, &relation, None),
        ),
    );
    workers::perform_async(
        redis,
        workers::activitypub_delivery(),
        vec![
            serde_json::json!(payload),
            serde_json::json!(target.id),
            serde_json::json!(account.inbox_url),
        ],
    )
    .await?;
    Ok(())
}
