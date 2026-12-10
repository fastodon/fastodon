use crate::vendor::ruby_string::is_blank;
use redis::aio::ConnectionManager;
use serde_json::Value;

use crate::app::helpers::json_ld_helper::blank;
use sqlx::PgPool;

use super::Activity;
use crate::app::lib::ostatus::tag_manager::OStatusTagManager;
use crate::app::lib::tag_manager::TagManager;
use crate::error::AppResult;
use crate::models::collection::Collection;
use crate::models::collection_item::CollectionItem;
use crate::models::featured_tag::FeaturedTag;
use crate::models::status_pin::StatusPin;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    MissingTarget,
    MissingRecord,
    RemovedPin(i64),
    RemovedFeaturedTag(i64),
    RemovedCollection(i64),
    RemovedCollectionItem(i64),
}

pub async fn perform(
    activity: &Activity,
    pool: &PgPool,
    redis: &mut ConnectionManager,
    tag_manager: &TagManager,
    ostatus: &OStatusTagManager,
) -> AppResult<Outcome> {
    let target = activity.json().get("target").unwrap_or(&Value::Null);
    if blank(target) {
        return Ok(Outcome::MissingTarget);
    }
    let target_uri = value_or_id(target);
    let account = crate::models::account::find(pool, activity.account().id).await?;

    if target_uri.as_deref() == account.featured_collection_url.as_deref() {
        if activity.object().get("type").and_then(Value::as_str) == Some("Hashtag") {
            return remove_featured_tag(activity, pool).await;
        }
        return remove_pin(activity, pool, redis, tag_manager, ostatus).await;
    }
    if target_uri.as_deref() == account.collections_url.as_deref() {
        return remove_collection(activity, pool).await;
    }
    remove_collection_item(activity, pool, target).await
}

fn value_or_id(value: &Value) -> Option<String> {
    match crate::app::helpers::json_ld_helper::value_or_id(value) {
        Some(Value::String(value)) => Some(value),
        _ => None,
    }
}

async fn remove_pin(
    activity: &Activity,
    pool: &PgPool,
    redis: &mut ConnectionManager,
    tag_manager: &TagManager,
    ostatus: &OStatusTagManager,
) -> AppResult<Outcome> {
    let object_uri = activity.object_uri();
    let Some(status_id) = activity
        .status_from_uri(pool, object_uri.as_deref(), tag_manager, ostatus)
        .await?
    else {
        return Ok(Outcome::MissingRecord);
    };
    let Some(pin) = StatusPin::find_by_pair(pool, activity.account().id, status_id).await? else {
        return Ok(Outcome::MissingRecord);
    };
    pin.destroy(pool, redis).await?;
    Ok(Outcome::RemovedPin(pin.id))
}

async fn remove_featured_tag(activity: &Activity, pool: &PgPool) -> AppResult<Outcome> {
    let Some(name) = activity
        .object()
        .get("name")
        .and_then(Value::as_str)
        .map(|name| name.strip_prefix('#').unwrap_or(name))
        .filter(|name| !is_blank(name))
    else {
        return Ok(Outcome::MissingRecord);
    };
    let normalized = crate::app::lib::hashtag_normalizer::normalize(name);
    let Some(tag) = FeaturedTag::by_name(pool, activity.account().id, &normalized).await? else {
        return Ok(Outcome::MissingRecord);
    };
    tag.destroy(pool).await?;
    Ok(Outcome::RemovedFeaturedTag(tag.id))
}

async fn remove_collection(activity: &Activity, pool: &PgPool) -> AppResult<Outcome> {
    let Some(uri) = value_or_id(activity.object()) else {
        return Ok(Outcome::MissingRecord);
    };
    let Some(collection) =
        Collection::find_by_account_and_uri(pool, activity.account().id, &uri).await?
    else {
        return Ok(Outcome::MissingRecord);
    };
    collection.destroy(pool).await?;
    Ok(Outcome::RemovedCollection(collection.id))
}

async fn remove_collection_item(
    activity: &Activity,
    pool: &PgPool,
    target: &Value,
) -> AppResult<Outcome> {
    let Some(target_uri) = target.as_str() else {
        return Ok(Outcome::MissingRecord);
    };
    let Some(collection) =
        Collection::find_by_account_and_uri(pool, activity.account().id, target_uri).await?
    else {
        return Ok(Outcome::MissingRecord);
    };
    let Some(uri) = value_or_id(activity.object()) else {
        return Ok(Outcome::MissingRecord);
    };
    let Some(item) = CollectionItem::find_by_collection_and_uri(pool, collection.id, &uri).await?
    else {
        return Ok(Outcome::MissingRecord);
    };
    item.destroy(pool).await?;
    Ok(Outcome::RemovedCollectionItem(item.id))
}
