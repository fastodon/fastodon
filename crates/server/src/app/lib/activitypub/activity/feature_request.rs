use serde_json::Value;

use super::Activity;
use crate::app::services::activitypub_context::Context;
use crate::app::workers;
use crate::error::AppResult;
use crate::models::account::AccountRow;
use crate::models::collection::Collection;
use crate::models::collection_item::{CollectionItem, State};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    MismatchedHost,
    Noop,
    Accepted(i64),
    Rejected,
}

pub async fn perform(context: &mut Context<'_>, activity: &Activity) -> AppResult<Outcome> {
    let account = crate::models::account::find(context.pool, activity.account().id).await?;
    let activity_id = activity.json().get("id").and_then(Value::as_str);

    if crate::app::helpers::json_ld_helper::non_matching_uri_hosts(&account.uri, activity_id)
        .unwrap_or(true)
    {
        return Ok(Outcome::MismatchedHost);
    }

    let Some(collection) = find_or_fetch_collection(context, activity, &account).await? else {
        return Ok(Outcome::Noop);
    };

    let object_uri = match crate::app::helpers::json_ld_helper::value_or_id(
        activity.json().get("object").unwrap_or(&Value::Null),
    ) {
        Some(Value::String(uri)) => uri,
        _ => return Ok(Outcome::Noop),
    };
    let featured_ids = crate::app::lib::activitypub_tag_manager::uris_to_local_accounts(
        context.pool,
        &[object_uri.as_str()],
        context.tag_manager,
    )
    .await?;
    let Some(featured_id) = featured_ids.first().copied() else {
        return Ok(Outcome::Noop);
    };
    let featured = crate::models::account::find(context.pool, featured_id).await?;

    let allowed = crate::policies::status_policy::AccountRelationshipPolicy::load(
        context.pool,
        featured.id,
        Some(account.id),
    )
    .await?
    .feature();

    if allowed {
        accept(context, activity, &account, &collection, &featured).await
    } else {
        reject(context, activity, &account, &collection, &featured).await
    }
}

async fn accept(
    context: &mut Context<'_>,
    activity: &Activity,
    account: &AccountRow,
    collection: &Collection,
    featured: &AccountRow,
) -> AppResult<Outcome> {
    let position =
        crate::models::collection_item::next_position(context.pool, collection.id).await?;
    let item = sqlx::query_as::<_, CollectionItem>(sqlx::AssertSqlSafe(format!(
        "INSERT INTO collection_items \
         (collection_id, account_id, activity_uri, \"position\", state, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, $5, (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC')) \
         RETURNING {}",
        crate::models::collection_item::COLUMNS
    )))
    .bind(collection.id)
    .bind(featured.id)
    .bind(activity.json().get("id").and_then(Value::as_str))
    .bind(position)
    .bind(State::Accepted.as_i32())
    .fetch_one(context.pool)
    .await?;

    sqlx::query("UPDATE collections SET item_count = item_count + 1 WHERE id = $1")
        .bind(collection.id)
        .execute(context.pool)
        .await?;

    workers::perform_async(
        context.redis,
        workers::local_notification(),
        vec![
            serde_json::json!(featured.id),
            serde_json::json!(item.id),
            serde_json::json!("CollectionItem"),
            serde_json::json!("added_to_collection"),
        ],
    )
    .await?;

    deliver(
        context,
        account,
        collection,
        featured,
        &item,
        crate::app::serializers::ap_serializer::accept_feature_request,
    )
    .await?;

    Ok(Outcome::Accepted(item.id))
}

async fn reject(
    context: &mut Context<'_>,
    activity: &Activity,
    account: &AccountRow,
    collection: &Collection,
    featured: &AccountRow,
) -> AppResult<Outcome> {
    let item = CollectionItem {
        id: 0,
        account_id: Some(featured.id),
        activity_uri: activity
            .json()
            .get("id")
            .and_then(Value::as_str)
            .map(str::to_owned),
        approval_last_verified_at: None,
        approval_uri: None,
        collection_id: collection.id,
        created_at: context.now.naive_utc(),
        object_uri: None,
        position: 0,
        state: State::Rejected.as_i32(),
        updated_at: context.now.naive_utc(),
        uri: None,
    };

    deliver(
        context,
        account,
        collection,
        featured,
        &item,
        crate::app::serializers::ap_serializer::reject_feature_request,
    )
    .await?;

    Ok(Outcome::Rejected)
}

async fn deliver(
    context: &mut Context<'_>,
    account: &AccountRow,
    collection: &Collection,
    featured: &AccountRow,
    item: &CollectionItem,
    serializer: fn(
        &crate::app::serializers::ap_serializer::Ctx,
        &crate::app::serializers::ap_serializer::FeatureRecord,
    ) -> crate::app::serializers::ap_serializer::Doc,
) -> AppResult<()> {
    let owner = crate::models::account::find(context.pool, collection.account_id).await?;
    let record = crate::app::serializers::ap_serializer::FeatureRecord {
        id: item.id,
        activity_uri: item.activity_uri.clone(),
        account: crate::app::lib::inline_renderer::account_ref(featured),
        account_id: featured.id,
        collection: crate::app::serializers::ap_serializer::CollectionRef {
            id: collection.id,
            local: collection.local,
            uri: collection.uri.clone(),
            url: collection.url.clone(),
            account: crate::app::lib::inline_renderer::account_ref(&owner),
            account_id: collection.account_id,
        },
    };

    let payload = crate::vendor::active_support_json::encode(
        &crate::app::serializers::ap_serializer::render(&serializer(context.ap_ctx, &record)),
    );

    workers::perform_async(
        context.redis,
        workers::activitypub_delivery(),
        vec![
            serde_json::json!(payload),
            serde_json::json!(featured.id),
            serde_json::json!(account.inbox_url),
        ],
    )
    .await?;

    Ok(())
}

async fn find_or_fetch_collection(
    context: &mut Context<'_>,
    activity: &Activity,
    account: &AccountRow,
) -> AppResult<Option<Collection>> {
    let uri = match crate::app::helpers::json_ld_helper::value_or_id(
        activity.json().get("instrument").unwrap_or(&Value::Null),
    ) {
        Some(Value::String(uri)) => uri,
        _ => return Ok(None),
    };

    if let Some(collection) =
        Collection::find_by_account_and_uri(context.pool, account.id, &uri).await?
    {
        return Ok(Some(collection));
    }

    let fetched = crate::app::services::activitypub_fetch_remote_featured_collection_service::call(
        context, &uri, None, None, None,
    )
    .await?;

    Ok(fetched.filter(|collection| collection.account_id == account.id))
}
