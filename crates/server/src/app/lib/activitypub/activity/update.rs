use crate::vendor::ruby_string::is_blank;
use serde_json::Value;

use super::Activity;
use crate::app::services::activitypub_context::Context;
use crate::app::services::activitypub_process_activity_service::ActorVerifier;
use crate::error::AppResult;
use crate::models::concerns::attachmentable::Storage;
use crate::models::status::StatusRow;

pub const OBJECT_AGE_THRESHOLD: i64 = 24 * 60 * 60;

pub const ACTOR_TYPES: [&str; 5] = ["Application", "Group", "Organization", "Person", "Service"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Noop,
    Rejected,
    AccountUpdated(Option<i64>),
    StatusUpdated(i64),
    CollectionUpdated(i64),
}

pub async fn perform<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    activity: &mut Activity,
) -> AppResult<Outcome> {
    let account = crate::models::account::find(context.pool, activity.account().id).await?;
    account
        .schedule_refresh_if_stale(context.pool, context.redis, context.now.timestamp())
        .await?;

    activity.dereference_object(context).await?;

    let declared = activity
        .object()
        .get("type")
        .cloned()
        .unwrap_or(Value::Null);
    let is = |wanted: &str| {
        crate::app::helpers::json_ld_helper::equals_or_includes(
            &declared,
            &Value::String(wanted.to_owned()),
        )
    };

    if ACTOR_TYPES.iter().any(|wanted| is(wanted)) {
        return update_account(context, storage, activity, &account).await;
    }
    if activity.supported_object_type() || activity.converted_object_type() {
        return update_status(verifier, context, storage, activity, &account).await;
    }
    if is("FeaturedCollection") {
        return update_collection(context, activity, &account).await;
    }

    Ok(Outcome::Noop)
}

async fn update_account(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    activity: &Activity,
    account: &crate::models::account::AccountRow,
) -> AppResult<Outcome> {
    if Some(account.uri.as_str()) != activity.object_uri().as_deref() {
        tracing::info!("{}", activity.rejection_message());
        return Ok(Outcome::Rejected);
    }

    let updated = crate::app::services::activitypub_process_account_service::call(
        context,
        storage,
        &account.username,
        account.domain.as_deref().unwrap_or_default(),
        activity.object(),
        &crate::app::services::activitypub_process_account_service::Options {
            signed_with_known_key: true,
            request_id: activity.options().request_id.clone(),
            ..Default::default()
        },
    )
    .await?;

    Ok(Outcome::AccountUpdated(updated.map(|row| row.id)))
}

async fn update_status<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    activity: &mut Activity,
    account: &crate::models::account::AccountRow,
) -> AppResult<Outcome> {
    let object_uri = activity.object_uri();
    if crate::app::helpers::json_ld_helper::non_matching_uri_hosts(
        &account.uri,
        object_uri.as_deref(),
    )
    .unwrap_or(true)
    {
        tracing::info!("{}", activity.rejection_message());
        return Ok(Outcome::Rejected);
    }
    let Some(object_uri) = object_uri else {
        tracing::info!("{}", activity.rejection_message());
        return Ok(Outcome::Rejected);
    };

    let mut status_id = find_status(context, account.id, &object_uri).await?;

    if status_id.is_none()
        && (account.decision(false).is_suspended() || object_too_old(context, activity))
    {
        return Ok(Outcome::Noop);
    }

    if status_id.is_none() {
        let created =
            Box::pin(super::create::perform(verifier, context, storage, activity)).await?;
        status_id = match created {
            super::create::Outcome::Created(id) | super::create::Outcome::Existing(id) => Some(id),
            _ => None,
        };
    }

    let Some(status_id) = status_id else {
        return Ok(Outcome::Noop);
    };
    let mut status = StatusRow::find(context.pool, status_id).await?;

    crate::app::services::activitypub_process_status_update_service::call(
        verifier,
        context,
        storage,
        &mut status,
        activity.json(),
        activity.object(),
        activity.options().request_id.as_deref(),
        activity.options().forwardable_json.as_ref(),
    )
    .await?;

    Ok(Outcome::StatusUpdated(status.id))
}

async fn update_collection(
    context: &mut Context<'_>,
    activity: &Activity,
    account: &crate::models::account::AccountRow,
) -> AppResult<Outcome> {
    if crate::app::helpers::json_ld_helper::non_matching_uri_hosts(
        &account.uri,
        activity.object_uri().as_deref(),
    )
    .unwrap_or(true)
    {
        tracing::info!("{}", activity.rejection_message());
        return Ok(Outcome::Rejected);
    }

    let processed = crate::app::services::activitypub_process_featured_collection_service::call(
        context,
        account,
        activity.object(),
        None,
    )
    .await?;

    Ok(match processed {
        Some(collection) => Outcome::CollectionUpdated(collection.id),
        None => Outcome::Noop,
    })
}

fn object_too_old(context: &Context<'_>, activity: &Activity) -> bool {
    let Some(published) = activity
        .object()
        .get("published")
        .and_then(Value::as_str)
        .filter(|value| !is_blank(value))
    else {
        return false;
    };
    let Some(parsed) = crate::vendor::ruby_datetime::parse_activitypub_datetime(published) else {
        return false;
    };
    parsed.and_utc().timestamp() < context.now.timestamp() - OBJECT_AGE_THRESHOLD
}

async fn find_status(context: &Context<'_>, account_id: i64, uri: &str) -> AppResult<Option<i64>> {
    Ok(sqlx::query_scalar::<_, i64>(
        "SELECT id FROM statuses WHERE deleted_at IS NULL AND uri = $1 AND account_id = $2 \
         ORDER BY id DESC LIMIT 1",
    )
    .bind(uri)
    .bind(account_id)
    .fetch_optional(context.pool)
    .await?)
}
