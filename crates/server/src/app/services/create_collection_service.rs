use std::collections::HashSet;

use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::serializers::ap_serializer::Ctx;
use crate::app::services::collection_payload;
use crate::app::workers;
use crate::error::{AppError, AppResult};
use crate::models::account::{self, AccountRow};
use crate::models::collection::{Collection, CollectionAttributes, NewCollectionItem};
use crate::models::collection_item::build_activity_uri;
use crate::models::tag::TagRow;
use crate::models::user_role::{UserRoleRow, EVERYONE_ROLE_ID};
use crate::policies::status_policy::AccountRelationshipPolicy;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Params {
    pub name: Option<String>,
    pub description: Option<String>,
    pub language: Option<String>,
    pub sensitive: Option<bool>,
    pub discoverable: Option<bool>,
    pub tag_name: Option<String>,
    pub account_ids: Vec<i64>,
}

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    params: &Params,
    owner: &AccountRow,
    supported_languages: &[&str],
    context: &Ctx,
) -> AppResult<Collection> {
    let mut seen = HashSet::new();
    let mut accounts = Vec::new();
    for account_id in &params.account_ids {
        if seen.insert(*account_id) {
            accounts.push(account::find(pool, *account_id).await?);
        }
    }

    let tag_id = match &params.tag_name {
        Some(name) => TagRow::find_or_create_by_names_indexed(pool, redis, &[name])
            .await?
            .first()
            .map(|tag| tag.id),
        None => None,
    };

    let mut new_items = Vec::with_capacity(accounts.len());
    for target in &accounts {
        let policy = AccountRelationshipPolicy::load(pool, target.id, Some(owner.id)).await?;
        if !policy.feature() {
            return Err(AppError::NotPermitted);
        }
        new_items.push(NewCollectionItem {
            account_id: target.id,
            account_local: target.is_local(),
            activity_uri: (!target.is_local()).then(|| build_activity_uri(&owner.uri)),
        });
    }

    let role_id: Option<i64> =
        sqlx::query_scalar("SELECT role_id FROM users WHERE account_id = $1")
            .bind(owner.id)
            .fetch_optional(pool)
            .await?
            .ok_or(AppError::NotFound)?;
    let role = UserRoleRow::find(pool, role_id.unwrap_or(EVERYONE_ROLE_ID)).await?;
    let attributes = CollectionAttributes {
        account_id: Some(owner.id),
        name: params.name.clone(),
        description: params.description.clone(),
        description_html: None,
        local: Some(true),
        sensitive: params.sensitive,
        discoverable: params.discoverable,
        uri: None,
        original_number_of_items: None,
        language: params.language.clone(),
        tag_id,
        url: None,
    };
    let (collection, items) = Collection::create(
        pool,
        &attributes,
        &new_items,
        supported_languages,
        i64::from(role.collection_limit),
    )
    .await?;

    for (target, item) in accounts.iter().zip(&items) {
        if target.is_local() {
            workers::perform_async(
                redis,
                workers::local_notification(),
                vec![
                    serde_json::json!(target.id),
                    serde_json::json!(item.id),
                    serde_json::json!("CollectionItem"),
                    serde_json::json!("added_to_collection"),
                ],
            )
            .await?;
        }
    }

    workers::perform_async(
        redis,
        workers::activitypub_collection_raw_distribution(),
        vec![
            serde_json::json!(collection_payload::add_json(pool, context, &collection).await?),
            serde_json::json!(collection.id),
        ],
    )
    .await?;

    for (target, item) in accounts.iter().zip(&items) {
        if !target.is_local() {
            workers::perform_async(
                redis,
                workers::activitypub_feature_request(),
                vec![serde_json::json!(item.id)],
            )
            .await?;
        }
    }
    Ok(collection)
}
