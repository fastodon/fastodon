use serde_json::Value;

use crate::app::services::activitypub_context::Context;
use crate::app::workers;
use crate::error::{AppError, AppResult};
use crate::models::collection::Collection;
use crate::models::collection_item::CollectionItem;
use crate::models::concerns::attachmentable::Storage;

pub const PROCESSING_DELAY_MIN: i64 = 30;

pub const PROCESSING_DELAY_MAX: i64 = 600;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Skipped,
    Processed(i64),
}

pub async fn call(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    collection: &Collection,
    uri_or_object: &Value,
    position: Option<i32>,
    request_id: Option<&str>,
) -> AppResult<Outcome> {
    let item_json = match uri_or_object {
        Value::String(uri) => {
            let draft = context.signer_for(None).await?;
            let signing = draft.map(
                crate::app::lib::http_signature_draft::HttpSignatureDraft::into_request_signer,
            );
            let signer = signing.as_ref();
            crate::app::helpers::json_ld_helper::fetch_resource(
                uri,
                false,
                crate::app::helpers::json_ld_helper::RaiseOnError::None,
                context.date,
                context.environment,
                signer,
                crate::app::lib::request::DEFAULT_BODY_LIMIT,
            )
            .await?
        }
        other => Some(other.clone()),
    };

    let Some(item_json) = item_json else {
        return Ok(Outcome::Skipped);
    };

    let actor_uri = uri_of(item_json.get("featuredObject"));
    let approval_uri = uri_of(item_json.get("featureAuthorization"));
    let item_id = item_json.get("id").and_then(Value::as_str);

    if crate::app::helpers::json_ld_helper::non_matching_uri_hosts(
        collection.uri.as_deref().unwrap_or_default(),
        item_id,
    )
    .unwrap_or(true)
    {
        return Ok(Outcome::Skipped);
    }

    let local_actor = crate::app::lib::activitypub_tag_manager::local_uri(
        actor_uri.as_deref(),
        context.tag_manager,
    );

    if !local_actor
        && crate::app::helpers::json_ld_helper::non_matching_uri_hosts(
            actor_uri.as_deref().unwrap_or_default(),
            approval_uri.as_deref(),
        )
        .unwrap_or(true)
    {
        return Ok(Outcome::Skipped);
    }

    if non_supported_object_type(context, actor_uri.as_deref(), local_actor).await? {
        return Ok(Outcome::Skipped);
    }

    let Some(item_id) = item_id.map(str::to_owned) else {
        return Ok(Outcome::Skipped);
    };

    let item = FeaturedItem {
        json: &item_json,
        id: &item_id,
        actor_uri: actor_uri.as_deref(),
        approval_uri: approval_uri.as_deref(),
    };
    let mut locked_redis = context.redis.clone();
    let outcome = crate::models::concerns::lockable::with_redis_lock(
        &mut locked_redis,
        &format!("collection_item:{item_id}"),
        crate::models::concerns::lockable::DEFAULT_AUTORELEASE,
        true,
        crate::vendor::secure_random::uuid(),
        || locked(context, storage, collection, &item, position, request_id),
    )
    .await
    .map_err(|error| match error {
        crate::models::concerns::lockable::Error::Redis(error) => AppError::Redis(error),
        other => AppError::Internal(other.to_string()),
    })?;

    outcome
        .transpose()?
        .ok_or_else(|| AppError::Internal("collection item lock was not held".to_owned()))
}

struct FeaturedItem<'a> {
    json: &'a Value,
    id: &'a str,
    actor_uri: Option<&'a str>,
    approval_uri: Option<&'a str>,
}

async fn locked(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    collection: &Collection,
    featured: &FeaturedItem<'_>,
    position: Option<i32>,
    request_id: Option<&str>,
) -> AppResult<Outcome> {
    let FeaturedItem {
        json: item_json,
        id: item_id,
        actor_uri,
        approval_uri,
    } = *featured;
    let mut item = match resolve_item(context, collection, item_json, item_id, actor_uri).await? {
        Some(item) => item,
        None => return Ok(Outcome::Skipped),
    };

    let next_position = position.unwrap_or(item.position);
    let updated = sqlx::query_as::<_, CollectionItem>(sqlx::AssertSqlSafe(format!(
        "UPDATE collection_items SET uri = $2, object_uri = $3, \"position\" = $4, \
         updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1 RETURNING {}",
        crate::models::collection_item::COLUMNS
    )))
    .bind(item.id)
    .bind(item_id)
    .bind(actor_uri)
    .bind(next_position)
    .fetch_one(context.pool)
    .await?;
    item = updated;

    let account_local = match item.account_id {
        Some(account_id) => crate::models::account::find(context.pool, account_id)
            .await?
            .is_local(),
        None => false,
    };

    if !account_local {
        let verified = crate::app::services::activitypub_verify_featured_item_service::call(
            context,
            storage,
            &mut item,
            approval_uri,
            request_id,
        )
        .await?;
        if verified.is_err() {
            workers::perform_in(
                context.redis,
                workers::activitypub_verify_featured_item(),
                (PROCESSING_DELAY_MIN
                    + crate::vendor::secure_random::random_below(
                        PROCESSING_DELAY_MAX - PROCESSING_DELAY_MIN,
                    )) as f64,
                vec![
                    serde_json::json!(item.id),
                    match approval_uri {
                        Some(uri) => Value::String(uri.to_owned()),
                        None => Value::Null,
                    },
                    match request_id {
                        Some(request_id) => Value::String(request_id.to_owned()),
                        None => Value::Null,
                    },
                ],
            )
            .await?;
        }
    }

    Ok(Outcome::Processed(item.id))
}

async fn resolve_item(
    context: &mut Context<'_>,
    collection: &Collection,
    item_json: &Value,
    item_id: &str,
    actor_uri: Option<&str>,
) -> AppResult<Option<CollectionItem>> {
    if let Some(existing) =
        CollectionItem::find_by_collection_and_uri(context.pool, collection.id, item_id).await?
    {
        return Ok(Some(existing));
    }

    let local_account_ids = crate::app::lib::activitypub_tag_manager::uris_to_local_accounts(
        context.pool,
        &[actor_uri.unwrap_or_default()],
        context.tag_manager,
    )
    .await?;
    if let Some(local_account_id) = local_account_ids.first() {
        let pre_approved =
            CollectionItem::accepted_partial(context.pool, *local_account_id).await?;
        if let Some(item) = pre_approved
            .into_iter()
            .find(|item| item.collection_id == collection.id)
        {
            return Ok(Some(item));
        }
    }

    let count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM collection_items WHERE collection_id = $1")
            .bind(collection.id)
            .fetch_one(context.pool)
            .await?;
    if count
        >= crate::app::services::activitypub_process_featured_collection_service::ITEMS_LIMIT as i64
    {
        return Ok(None);
    }

    let created_at = item_json
        .get("published")
        .and_then(Value::as_str)
        .and_then(crate::vendor::ruby_datetime::parse_activitypub_datetime);
    let position =
        crate::models::collection_item::next_position(context.pool, collection.id).await?;

    let item = sqlx::query_as::<_, CollectionItem>(sqlx::AssertSqlSafe(format!(
        "INSERT INTO collection_items (collection_id, \"position\", state, created_at, updated_at) \
         VALUES ($1, $2, $3, COALESCE($4, (now() AT TIME ZONE 'UTC')), \
                 (now() AT TIME ZONE 'UTC')) RETURNING {}",
        crate::models::collection_item::COLUMNS
    )))
    .bind(collection.id)
    .bind(position)
    .bind(crate::models::collection_item::State::Pending.as_i32())
    .bind(created_at)
    .fetch_one(context.pool)
    .await?;

    sqlx::query("UPDATE collections SET item_count = item_count + 1 WHERE id = $1")
        .bind(collection.id)
        .execute(context.pool)
        .await?;

    Ok(Some(item))
}

async fn non_supported_object_type(
    context: &Context<'_>,
    actor_uri: Option<&str>,
    local_actor: bool,
) -> AppResult<bool> {
    if local_actor {
        return Ok(false);
    }
    let Some(actor_uri) = actor_uri else {
        return Ok(true);
    };

    let known: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM accounts WHERE uri = $1)")
        .bind(actor_uri)
        .fetch_one(context.pool)
        .await?;
    if known {
        return Ok(false);
    }

    let draft = context.signer_for(None).await?;
    let signing =
        draft.map(crate::app::lib::http_signature_draft::HttpSignatureDraft::into_request_signer);
    let signer = signing.as_ref();
    let object_json = crate::app::helpers::json_ld_helper::fetch_resource(
        actor_uri,
        false,
        crate::app::helpers::json_ld_helper::RaiseOnError::Temporary,
        context.date,
        context.environment,
        signer,
        crate::app::lib::request::DEFAULT_BODY_LIMIT,
    )
    .await?;

    let declared = object_json
        .as_ref()
        .and_then(|json| json.get("type"))
        .cloned()
        .unwrap_or(Value::Null);
    let supported = crate::app::helpers::json_ld_helper::as_array(&declared)
        .iter()
        .filter_map(Value::as_str)
        .any(|value| {
            crate::app::services::activitypub_fetch_remote_actor_service::SUPPORTED_TYPES
                .contains(&value)
        });

    Ok(!supported)
}

fn uri_of(value: Option<&Value>) -> Option<String> {
    match crate::app::helpers::json_ld_helper::value_or_id(value.unwrap_or(&Value::Null)) {
        Some(Value::String(uri)) => Some(uri),
        _ => None,
    }
}
