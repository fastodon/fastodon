use crate::vendor::ruby_string::is_blank;
use serde_json::Value;

use crate::app::services::activitypub_context::Context;
use crate::app::workers;
use crate::error::{AppError, AppResult};
use crate::models::account::AccountRow;
use crate::models::collection::{Collection, RemoteCollectionAttributes};

pub const ITEMS_LIMIT: usize = 150;

pub async fn call(
    context: &mut Context<'_>,
    account: &AccountRow,
    json: &Value,
    request_id: Option<&str>,
) -> AppResult<Option<Collection>> {
    let id = json.get("id").and_then(Value::as_str);
    if crate::app::helpers::json_ld_helper::non_matching_uri_hosts(&account.uri, id).unwrap_or(true)
    {
        return Ok(None);
    }
    if json.get("attributedTo").and_then(Value::as_str) != Some(account.uri.as_str()) {
        return Ok(None);
    }
    let Some(uri) = id else {
        return Ok(None);
    };

    let mut locked_redis = context.redis.clone();
    let outcome = crate::models::concerns::lockable::with_redis_lock(
        &mut locked_redis,
        &format!("collection:{uri}"),
        crate::models::concerns::lockable::DEFAULT_AUTORELEASE,
        true,
        crate::vendor::secure_random::uuid(),
        || locked(context, account, json, uri, request_id),
    )
    .await
    .map_err(|error| match error {
        crate::models::concerns::lockable::Error::Redis(error) => AppError::Redis(error),
        other => AppError::Internal(other.to_string()),
    })?;

    outcome.transpose().map(Option::flatten)
}

async fn locked(
    context: &mut Context<'_>,
    account: &AccountRow,
    json: &Value,
    uri: &str,
    request_id: Option<&str>,
) -> AppResult<Option<Collection>> {
    let attributes = attributes(context, json).await?;
    let (collection, saved, previously_new) =
        crate::models::collection::upsert_remote(context.pool, account.id, uri, &attributes)
            .await?;

    let items: Vec<Value> = json
        .get("orderedItems")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .take(ITEMS_LIMIT)
        .collect();

    let item_uris: Vec<String> = items
        .iter()
        .filter_map(
            |item| match crate::app::helpers::json_ld_helper::value_or_id(item) {
                Some(Value::String(uri)) => Some(uri),
                _ => None,
            },
        )
        .collect();

    sqlx::query("DELETE FROM collection_items WHERE collection_id = $1 AND NOT (uri = ANY($2))")
        .bind(collection.id)
        .bind(&item_uris)
        .execute(context.pool)
        .await?;
    sync_item_count(context, collection.id).await?;

    for (index, item) in items.iter().enumerate() {
        workers::perform_async(
            context.redis,
            workers::activitypub_process_featured_item(),
            vec![
                serde_json::json!(collection.id),
                item.clone(),
                serde_json::json!(index + 1),
                match request_id {
                    Some(request_id) => Value::String(request_id.to_owned()),
                    None => Value::Null,
                },
            ],
        )
        .await?;
    }

    crate::app::services::notify_of_collection_update_service::call(
        context.pool,
        context.redis,
        &collection,
        saved,
        previously_new,
    )
    .await?;

    Ok(Some(collection))
}

async fn sync_item_count(context: &Context<'_>, collection_id: i64) -> AppResult<()> {
    sqlx::query(
        "UPDATE collections SET item_count = \
         (SELECT COUNT(*) FROM collection_items WHERE collection_id = $1) WHERE id = $1",
    )
    .bind(collection_id)
    .execute(context.pool)
    .await?;
    Ok(())
}

async fn attributes(context: &Context<'_>, json: &Value) -> AppResult<RemoteCollectionAttributes> {
    let summary_map = json.get("summaryMap").and_then(Value::as_object);
    let summary = summary_map
        .and_then(|map| map.values().next())
        .and_then(Value::as_str)
        .or_else(|| json.get("summary").and_then(Value::as_str))
        .unwrap_or_default();
    let language = summary_map.and_then(|map| map.keys().next()).cloned();

    let tag_name = json
        .get("topic")
        .and_then(|topic| topic.get("name"))
        .and_then(Value::as_str);
    let tag_id = match tag_name {
        Some(name) => crate::models::tag::TagRow::find_normalized(context.pool, name)
            .await?
            .map(|tag| tag.id),
        None => None,
    };

    Ok(RemoteCollectionAttributes {
        name: truncate(
            json.get("name").and_then(Value::as_str).unwrap_or_default(),
            crate::models::collection::NAME_LENGTH_HARD_LIMIT,
        ),
        description_html: Some(truncate(
            summary,
            crate::models::collection::DESCRIPTION_LENGTH_HARD_LIMIT,
        )),
        language,
        sensitive: json
            .get("sensitive")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        discoverable: json
            .get("discoverable")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        original_number_of_items: json.get("totalItems").and_then(Value::as_i64).unwrap_or(0)
            as i32,
        tag_id,
        url: Some(url(json)),
    })
}

fn url(json: &Value) -> String {
    let fallback = json
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let candidate = match crate::app::helpers::json_ld_helper::url_to_href(
        json.get("url").unwrap_or(&Value::Null),
        Some("text/html"),
    ) {
        Value::String(url) => url,
        _ => return fallback,
    };
    if is_blank(&candidate)
        || crate::app::helpers::json_ld_helper::unsupported_uri_scheme(Some(&candidate))
    {
        return fallback;
    }
    candidate
}

fn truncate(value: &str, limit: usize) -> String {
    value.chars().take(limit).collect()
}
