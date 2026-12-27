use serde_json::Value;

use super::Activity;
use crate::app::services::activitypub_context::Context;
use crate::app::services::activitypub_process_activity_service::ActorVerifier;
use crate::app::workers;
use crate::error::AppResult;
use crate::models::account::AccountRow;
use crate::models::concerns::attachmentable::Storage;
use crate::models::status::{StatusRow, Visibility};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Rejected,
    DeletedFirst,
    ThroughRelay,
    Existing(i64),
    Created(i64),
}

pub async fn perform<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    activity: &Activity,
) -> AppResult<Outcome> {
    let activity_id = activity.json().get("id").and_then(Value::as_str);
    if activity
        .delete_arrived_first(context.redis, activity_id.unwrap_or_default())
        .await?
    {
        return Ok(Outcome::DeletedFirst);
    }

    let through_relay = requested_through_relay(context, activity).await?;
    if !related_to_local_activity(context, activity, through_relay).await? {
        return Ok(reject(activity));
    }
    if activity.object().is_null() {
        return Ok(reject(activity));
    }

    let object_uri =
        crate::app::helpers::json_ld_helper::value_or_id_string(Some(activity.object()))
            .unwrap_or_default();

    let mut locked_redis = context.redis.clone();
    let outcome = crate::models::concerns::lockable::with_redis_lock(
        &mut locked_redis,
        &format!("announce:{object_uri}"),
        crate::models::concerns::lockable::DEFAULT_AUTORELEASE,
        true,
        crate::vendor::secure_random::uuid(),
        || locked(verifier, context, storage, activity, through_relay),
    )
    .await?;

    outcome
        .transpose()?
        .ok_or_else(|| crate::error::AppError::Internal("announce lock was not held".to_owned()))
}

async fn locked<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    activity: &Activity,
    through_relay: bool,
) -> AppResult<Outcome> {
    let account = activity.account();

    let Some(original_id) = activity
        .resolve_status_from_object(verifier, context, storage)
        .await?
    else {
        return Ok(reject(activity));
    };
    let original = StatusRow::find(context.pool, original_id).await?;

    if !announceable(&original, account) {
        return Ok(reject(activity));
    }
    if through_relay {
        return Ok(Outcome::ThroughRelay);
    }

    if let Some(existing) = sqlx::query_scalar::<_, i64>(
        "SELECT id FROM statuses WHERE deleted_at IS NULL AND account_id = $1 \
           AND reblog_of_id = $2 ORDER BY id DESC LIMIT 1",
    )
    .bind(account.id)
    .bind(original.id)
    .fetch_optional(context.pool)
    .await?
    {
        return Ok(Outcome::Existing(existing));
    }

    let status = StatusRow::create(
        context.pool,
        context.redis,
        crate::models::status::NewStatus {
            account_id: account.id,
            text: String::new(),
            spoiler_text: String::new(),
            visibility: visibility_from_audience(activity, account).as_i32(),
            sensitive: false,
            language: None,
            in_reply_to_id: None,
            reblog_of_id: Some(original.id),
            uri: activity
                .json()
                .get("id")
                .and_then(Value::as_str)
                .map(str::to_owned),
            url: None,
            application_id: None,
            ordered_media_attachment_ids: None,
            with_quote: false,
            quote_approval_policy: 0,
            created_at: activity
                .json()
                .get("published")
                .and_then(Value::as_str)
                .and_then(crate::vendor::ruby_datetime::parse_activitypub_datetime),
            override_timestamps: activity.options().override_timestamps,
            rate_limit: false,
        },
    )
    .await?;

    crate::models::trends::register(context.pool, context.redis, &status, context.now).await?;

    distribute(context, activity, &status, &original, account).await?;

    Ok(Outcome::Created(status.id))
}

async fn distribute(
    context: &mut Context<'_>,
    activity: &Activity,
    status: &StatusRow,
    original: &StatusRow,
    account: &AccountRow,
) -> AppResult<()> {
    let original_author = crate::models::account::find(context.pool, original.account_id).await?;
    let by_following_group = account.actor_type.as_deref() == Some("Group")
        && original_author
            .is_following(context.pool, None, account.id)
            .await?;

    if original_author.is_local() && !by_following_group {
        workers::perform_async(
            context.redis,
            workers::local_notification(),
            vec![
                serde_json::json!(original.account_id),
                serde_json::json!(status.id),
                serde_json::json!("Status"),
                serde_json::json!("reblog"),
            ],
        )
        .await?;
    }

    let within_window = status.decision().within_realtime_window(
        status.created_at.and_utc().timestamp(),
        context.now.timestamp(),
    );
    if activity.options().override_timestamps || within_window {
        workers::perform_async(
            context.redis,
            workers::distribution(),
            vec![serde_json::json!(status.id)],
        )
        .await?;
    }

    Ok(())
}

fn reject(activity: &Activity) -> Outcome {
    tracing::info!("{}", activity.rejection_message());
    Outcome::Rejected
}

fn announceable(original: &StatusRow, account: &AccountRow) -> bool {
    original.account_id == account.id || original.is_distributable()
}

async fn related_to_local_activity(
    context: &mut Context<'_>,
    activity: &Activity,
    through_relay: bool,
) -> AppResult<bool> {
    if activity.followed_by_local_accounts(context.pool).await? || through_relay {
        return Ok(true);
    }

    let uri = activity.object_uri();
    let Some(status_id) = activity
        .status_from_uri(
            context.pool,
            uri.as_deref(),
            context.tag_manager,
            context.ostatus,
        )
        .await?
    else {
        return Ok(false);
    };
    let status = StatusRow::find(context.pool, status_id).await?;
    let author = crate::models::account::find(context.pool, status.account_id).await?;
    Ok(author.is_local())
}

async fn requested_through_relay(
    context: &mut Context<'_>,
    activity: &Activity,
) -> AppResult<bool> {
    if activity.requested_through_relay(context.pool).await? {
        return Ok(true);
    }
    crate::models::relay::Relay::accepted_for_account(context.pool, activity.account().id).await
}

fn visibility_from_audience(activity: &Activity, account: &AccountRow) -> Visibility {
    let audience = |key: &str| -> Vec<String> {
        crate::app::helpers::json_ld_helper::as_array(
            activity.json().get(key).unwrap_or(&Value::Null),
        )
        .iter()
        .filter_map(|item| crate::app::helpers::json_ld_helper::value_or_id_string(Some(item)))
        .collect()
    };

    let to = audience("to");
    let cc = audience("cc");

    if to
        .iter()
        .any(|uri| crate::app::lib::activitypub_tag_manager::public_collection(Some(uri)))
    {
        Visibility::Public
    } else if cc
        .iter()
        .any(|uri| crate::app::lib::activitypub_tag_manager::public_collection(Some(uri)))
    {
        Visibility::Unlisted
    } else if to.contains(&account.followers_url) {
        Visibility::Private
    } else {
        Visibility::Direct
    }
}
