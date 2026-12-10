use crate::vendor::ruby_string::is_blank;
use serde_json::Value;

use crate::app::helpers::json_ld_helper::blank;

use super::{Activity, StatusSource};
use crate::app::services::activitypub_context::Context;
use crate::app::services::activitypub_process_activity_service::ActorVerifier;
use crate::error::AppResult;
use crate::models::collection::Collection;
use crate::models::concerns::attachmentable::Storage;
use crate::models::featured_tag::FeaturedTag;
use crate::models::status::StatusRow;
use crate::models::status_pin::StatusPin;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    MissingTarget,
    Noop,
    Pinned(i64),
    FeaturedTag(i64),
    Collection(i64),
    CollectionItem(i64),
}

pub async fn perform<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    activity: &Activity,
) -> AppResult<Outcome> {
    let target = activity.json().get("target").unwrap_or(&Value::Null);
    if blank(target) {
        return Ok(Outcome::MissingTarget);
    }
    let target_uri = uri_of(target);
    let account = crate::models::account::find(context.pool, activity.account().id).await?;

    if target_uri.as_deref() == account.featured_collection_url.as_deref() {
        if activity.object().get("type").and_then(Value::as_str) == Some("Hashtag") {
            return add_featured_tag(context, activity, &account).await;
        }
        return add_featured(verifier, context, storage, activity, &account).await;
    }

    if target_uri.as_deref() == account.collections_url.as_deref() {
        return add_collection(context, activity, &account).await;
    }

    let Some(target_uri) = target_uri else {
        return Ok(Outcome::Noop);
    };
    let Some(collection) =
        Collection::find_by_account_and_uri(context.pool, account.id, &target_uri).await?
    else {
        return Ok(Outcome::Noop);
    };

    match crate::app::services::activitypub_process_featured_item_service::call(
        context,
        storage,
        &collection,
        activity.object(),
        None,
        activity.options().request_id.as_deref(),
    )
    .await?
    {
        crate::app::services::activitypub_process_featured_item_service::Outcome::Processed(id) => {
            Ok(Outcome::CollectionItem(id))
        }
        _ => Ok(Outcome::Noop),
    }
}

async fn add_featured<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    activity: &Activity,
    account: &crate::models::account::AccountRow,
) -> AppResult<Outcome> {
    let source = activity
        .status_from_object(context.pool, context.tag_manager, context.ostatus)
        .await?;

    let status_id = match source {
        StatusSource::Known(id) => Some(id),
        StatusSource::SelfBoost(json) => {
            Box::pin(
                crate::app::services::activitypub_process_activity_service::perform_activity(
                    verifier,
                    context,
                    storage,
                    json,
                    account,
                    activity.options().clone(),
                ),
            )
            .await?;
            let uri = activity.object_uri();
            activity
                .status_from_uri(
                    context.pool,
                    uri.as_deref(),
                    context.tag_manager,
                    context.ostatus,
                )
                .await?
        }
        StatusSource::FetchActivityPub { uri, on_behalf_of } => {
            Box::pin(
                crate::app::services::activitypub_fetch_remote_status_service::call(
                    verifier,
                    context,
                    storage,
                    &uri,
                    &crate::app::services::activitypub_fetch_remote_status_service::Options {
                        on_behalf_of,
                        request_id: activity.options().request_id.clone(),
                        depth: Some(activity.options().depth),
                        ..Default::default()
                    },
                ),
            )
            .await?;
            activity
                .status_from_uri(
                    context.pool,
                    Some(&uri),
                    context.tag_manager,
                    context.ostatus,
                )
                .await?
        }
        StatusSource::FetchByUrl(_) | StatusSource::None => None,
    };

    let Some(status_id) = status_id else {
        return Ok(Outcome::Noop);
    };
    let status = StatusRow::find(context.pool, status_id).await?;
    if status.account_id != account.id {
        return Ok(Outcome::Noop);
    }
    if account.has_pinned(context.pool, status.id).await? {
        return Ok(Outcome::Noop);
    }

    let pin = StatusPin::create(context.pool, account.id, status.id).await?;
    Ok(Outcome::Pinned(pin.id))
}

async fn add_featured_tag(
    context: &mut Context<'_>,
    activity: &Activity,
    account: &crate::models::account::AccountRow,
) -> AppResult<Outcome> {
    let Some(name) = activity
        .object()
        .get("name")
        .and_then(Value::as_str)
        .map(|name| name.strip_prefix('#').unwrap_or(name))
        .filter(|name| !is_blank(name))
    else {
        return Ok(Outcome::Noop);
    };

    let tag = FeaturedTag::create_indexed(context.pool, context.redis, account.id, name).await?;
    Ok(Outcome::FeaturedTag(tag.id))
}

async fn add_collection(
    context: &mut Context<'_>,
    activity: &Activity,
    account: &crate::models::account::AccountRow,
) -> AppResult<Outcome> {
    let processed = crate::app::services::activitypub_process_featured_collection_service::call(
        context,
        account,
        activity.object(),
        activity.options().request_id.as_deref(),
    )
    .await?;

    Ok(match processed {
        Some(collection) => Outcome::Collection(collection.id),
        None => Outcome::Noop,
    })
}

fn uri_of(value: &Value) -> Option<String> {
    match crate::app::helpers::json_ld_helper::value_or_id(value) {
        Some(Value::String(uri)) => Some(uri),
        _ => None,
    }
}
