use sqlx::PgPool;

use crate::app::serializers::ap_serializer::{
    self, CollectionRef, Ctx, FeaturedCollection, FeaturedItem, Tag,
};
use crate::error::AppResult;
use crate::models::account;
use crate::models::collection::Collection;
use crate::models::collection_item::CollectionItem;
use crate::models::tag::TagRow;

fn collection_ref(collection: &Collection, owner: &account::AccountRow) -> CollectionRef {
    CollectionRef {
        id: collection.id,
        local: collection.local,
        uri: collection.uri.clone(),
        url: collection.url.clone(),
        account: crate::app::lib::inline_renderer::account_ref(owner),
        account_id: collection.account_id,
    }
}

async fn featured_item(
    pool: &PgPool,
    collection: &Collection,
    item: &CollectionItem,
) -> AppResult<(FeaturedItem, account::AccountRow)> {
    let owner = account::find(pool, collection.account_id).await?;
    let account_id = item.account_id.ok_or_else(|| {
        crate::error::AppError::Internal("collection item has no account".to_owned())
    })?;
    let featured_account = account::find(pool, account_id).await?;
    Ok((
        FeaturedItem {
            id: item.id,
            local: collection.local,
            uri: item.uri.clone(),
            account: crate::app::lib::inline_renderer::account_ref(&featured_account),
            account_id,
            approval_uri: item.approval_uri.clone(),
            created_at: item.created_at.and_utc().timestamp(),
            collection: collection_ref(collection, &owner),
        },
        featured_account,
    ))
}

async fn featured(pool: &PgPool, collection: &Collection) -> AppResult<FeaturedCollection> {
    let owner = account::find(pool, collection.account_id).await?;
    let collection_ref = collection_ref(collection, &owner);
    let items = sqlx::query_as::<_, CollectionItem>(sqlx::AssertSqlSafe(format!(
        "SELECT {} FROM collection_items \
         WHERE collection_id = $1 AND state = 1 ORDER BY \"position\" ASC",
        crate::models::collection_item::COLUMNS
    )))
    .bind(collection.id)
    .fetch_all(pool)
    .await?;
    let mut featured_items = Vec::with_capacity(items.len());
    for item in items {
        let account_id = item.account_id.ok_or_else(|| {
            crate::error::AppError::Internal("accepted collection item has no account".to_owned())
        })?;
        let featured_account = account::find(pool, account_id).await?;
        featured_items.push(FeaturedItem {
            id: item.id,
            local: collection.local,
            uri: item.uri,
            account: crate::app::lib::inline_renderer::account_ref(&featured_account),
            account_id,
            approval_uri: item.approval_uri,
            created_at: item.created_at.and_utc().timestamp(),
            collection: collection_ref.clone(),
        });
    }
    let topic = match collection.tag_id {
        Some(tag_id) => Some(Tag {
            name: TagRow::find(pool, tag_id).await?.name,
        }),
        None => None,
    };
    Ok(FeaturedCollection {
        collection: collection_ref,
        name: Some(collection.name.clone()),
        description: collection.description.clone(),
        language: collection.language.clone(),
        sensitive: collection.sensitive,
        discoverable: collection.discoverable,
        created_at: collection.created_at.and_utc().timestamp(),
        updated_at: collection.updated_at.and_utc().timestamp(),
        total_items: featured_items.len() as i64,
        topic,
        items: featured_items,
    })
}

pub(crate) async fn featured_json(
    pool: &PgPool,
    context: &Ctx,
    collection: &Collection,
) -> AppResult<serde_json::Value> {
    Ok(ap_serializer::render(&ap_serializer::featured_collection(
        context,
        &featured(pool, collection).await?,
    )))
}

pub(crate) async fn featured_item_json(
    pool: &PgPool,
    context: &Ctx,
    collection: &Collection,
    item: &CollectionItem,
) -> AppResult<serde_json::Value> {
    let (record, _) = featured_item(pool, collection, item).await?;
    Ok(ap_serializer::render(&ap_serializer::featured_item(
        context, &record,
    )))
}

pub(crate) async fn add_json(
    pool: &PgPool,
    context: &Ctx,
    collection: &Collection,
) -> AppResult<String> {
    let record = featured(pool, collection).await?;
    Ok(crate::vendor::active_support_json::encode(
        &ap_serializer::render(&ap_serializer::add_featured_collection(context, &record)),
    ))
}

pub(crate) async fn update_json(
    pool: &PgPool,
    context: &Ctx,
    collection: &Collection,
) -> AppResult<String> {
    let record = featured(pool, collection).await?;
    let object = ap_serializer::featured_collection(context, &record);
    let update = ap_serializer::UpdateFeaturedCollection {
        collection: record.collection,
        updated_at: collection.updated_at.and_utc().timestamp(),
        object,
    };
    Ok(crate::vendor::active_support_json::encode(
        &ap_serializer::render(&ap_serializer::update_featured_collection(context, &update)),
    ))
}

pub(crate) async fn remove_json(
    pool: &PgPool,
    context: &Ctx,
    collection: &Collection,
) -> AppResult<String> {
    let owner = account::find(pool, collection.account_id).await?;
    let record = collection_ref(collection, &owner);
    Ok(crate::vendor::active_support_json::encode(
        &ap_serializer::render(&ap_serializer::remove_featured_collection(context, &record)),
    ))
}

pub(crate) async fn add_item_json(
    pool: &PgPool,
    context: &Ctx,
    collection: &Collection,
    item: &CollectionItem,
) -> AppResult<String> {
    let (record, _) = featured_item(pool, collection, item).await?;
    Ok(crate::vendor::active_support_json::encode(
        &ap_serializer::render(&ap_serializer::add_featured_item(context, &record)),
    ))
}

pub(crate) async fn remove_item_json(
    pool: &PgPool,
    context: &Ctx,
    collection: &Collection,
    item: &CollectionItem,
) -> AppResult<String> {
    let (record, _) = featured_item(pool, collection, item).await?;
    Ok(crate::vendor::active_support_json::encode(
        &ap_serializer::render(&ap_serializer::remove_featured_item(context, &record)),
    ))
}

pub(crate) async fn delete_feature_authorization(
    pool: &PgPool,
    context: &Ctx,
    collection: &Collection,
    item: &CollectionItem,
) -> AppResult<(ap_serializer::Doc, account::AccountRow)> {
    let (record, signer) = featured_item(pool, collection, item).await?;
    let feature = ap_serializer::FeatureRecord {
        id: record.id,
        activity_uri: record.uri,
        account: record.account,
        account_id: record.account_id,
        collection: record.collection,
    };
    Ok((
        ap_serializer::delete_feature_authorization(context, &feature),
        signer,
    ))
}
