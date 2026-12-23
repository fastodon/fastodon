use crate::vendor::ruby_string::is_blank;
use std::time::Duration;

use serde_json::Value;

use super::Activity;
use crate::app::services::activitypub_context::Context;
use crate::app::workers;
use crate::error::{AppError, AppResult};
use crate::models::collection_item::CollectionItem;
use crate::models::concerns::attachmentable::Storage;
use crate::models::quote::Quote;
use crate::models::status::StatusRow;
use crate::models::tombstone::Tombstone;

pub const DELETE_PERSON_AUTORELEASE: Duration = Duration::from_secs(2 * 60 * 60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    PersonDeleted,
    FeatureAuthorizationRevoked(i64),
    StatusDeleted(i64),
    QuoteRevoked(i64),
    Noop,
}

pub async fn perform(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    activity: &Activity,
) -> AppResult<Outcome> {
    let object_uri = activity.object_uri();
    let mut account = crate::models::account::find(context.pool, activity.account().id).await?;

    if Some(account.uri.as_str()) == object_uri.as_deref() {
        return delete_person(context, storage, &mut account).await;
    }

    if let Some(mut item) = feature_authorization_from_object(context, activity, &account).await? {
        crate::app::services::delete_collection_item_service::call(
            context.pool,
            context.redis,
            &mut item,
            true,
            |_| String::new(),
        )
        .await?;
        return Ok(Outcome::FeatureAuthorizationRevoked(item.id));
    }

    delete_object(context, storage, activity, &account, object_uri).await
}

async fn delete_person(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    account: &mut crate::models::account::AccountRow,
) -> AppResult<Outcome> {
    let mut locked_redis = context.redis.clone();
    let outcome = crate::models::concerns::lockable::with_redis_lock(
        &mut locked_redis,
        &format!("delete_in_progress:{}", account.id),
        DELETE_PERSON_AUTORELEASE,
        false,
        crate::vendor::secure_random::uuid(),
        || {
            let mut delete_context = crate::app::services::delete_account_service::Context {
                pool: context.pool,
                redis: context.redis,
                ap_ctx: context.ap_ctx,
                now: context.now,
            };
            let options = crate::app::services::delete_account_service::Options {
                reserve_email: true,
                reserve_username: false,
                skip_activitypub: true,
                ..Default::default()
            };
            async move {
                crate::app::services::delete_account_service::call(
                    &mut delete_context,
                    storage,
                    account,
                    &options,
                )
                .await
            }
        },
    )
    .await
    .map_err(|error| match error {
        crate::models::concerns::lockable::Error::Redis(error) => AppError::Redis(error),
        other => AppError::Internal(other.to_string()),
    })?;

    outcome.transpose()?;
    Ok(Outcome::PersonDeleted)
}

async fn delete_object(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    activity: &Activity,
    account: &crate::models::account::AccountRow,
    object_uri: Option<String>,
) -> AppResult<Outcome> {
    let Some(object_uri) = object_uri else {
        return Ok(Outcome::Noop);
    };

    let mut locked_redis = context.redis.clone();
    let outcome = crate::models::concerns::lockable::with_redis_lock(
        &mut locked_redis,
        &format!("delete_status_in_progress:{object_uri}"),
        crate::models::concerns::lockable::DEFAULT_AUTORELEASE,
        false,
        crate::vendor::secure_random::uuid(),
        || locked(context, storage, activity, account, &object_uri),
    )
    .await
    .map_err(|error| match error {
        crate::models::concerns::lockable::Error::Redis(error) => AppError::Redis(error),
        other => AppError::Internal(other.to_string()),
    })?;

    Ok(outcome.transpose()?.unwrap_or(Outcome::Noop))
}

async fn locked(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    activity: &Activity,
    account: &crate::models::account::AccountRow,
    object_uri: &str,
) -> AppResult<Outcome> {
    if !crate::app::helpers::json_ld_helper::non_matching_uri_hosts(&account.uri, Some(object_uri))
        .unwrap_or(true)
    {
        let mut create_redis = context.redis.clone();
        let mut delete_redis = context.redis.clone();
        crate::models::concerns::lockable::with_redis_lock(
            &mut create_redis,
            &format!("create:{object_uri}"),
            crate::models::concerns::lockable::DEFAULT_AUTORELEASE,
            true,
            crate::vendor::secure_random::uuid(),
            || async { activity.delete_later(&mut delete_redis, object_uri).await },
        )
        .await
        .map_err(|error| match error {
            crate::models::concerns::lockable::Error::Redis(error) => AppError::Redis(error),
            other => AppError::Internal(other.to_string()),
        })?
        .transpose()?;

        Tombstone::find_or_create(context.pool, account.id, object_uri, None).await?;
    }

    match activity.object().get("type").and_then(Value::as_str) {
        Some("QuoteAuthorization") => revoke_quote(context, activity, account, object_uri).await,
        Some("Note") | Some("Question") => {
            delete_status(context, storage, activity, account, object_uri).await
        }
        _ => match delete_status(context, storage, activity, account, object_uri).await? {
            Outcome::Noop => revoke_quote(context, activity, account, object_uri).await,
            other => Ok(other),
        },
    }
}

async fn delete_status(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    activity: &Activity,
    account: &crate::models::account::AccountRow,
    object_uri: &str,
) -> AppResult<Outcome> {
    let mut status = find_status(context, account.id, object_uri).await?;
    if status.is_none() {
        if let Some(atom_uri) = activity.object().get("atomUri").and_then(Value::as_str) {
            if !is_blank(atom_uri) {
                status = find_status(context, account.id, atom_uri).await?;
            }
        }
    }

    let Some(mut status) = status else {
        return Ok(Outcome::Noop);
    };

    if let Some(forwardable_json) = activity
        .options()
        .forwardable_json
        .as_ref()
        .filter(|json| crate::app::helpers::json_ld_helper::present(json))
    {
        crate::app::lib::activitypub::forwarder::forward_if_forwardable(
            context.pool,
            context.redis,
            account.id,
            forwardable_json,
            status.id,
            status.visibility,
        )
        .await?;
    }

    let revocation = crate::app::services::revoke_quote_service::Revocation::of_status_inbound(
        context, status.id,
    )
    .await?;
    let mut remove_context = crate::app::services::remove_status_service::Context {
        pool: context.pool,
        redis: context.redis,
        s3_permissions: context.s3_permissions,
        cache_buster_enabled: context.cache_buster_enabled,
        now: context.now,
    };
    crate::app::services::remove_status_service::call(
        &mut remove_context,
        storage,
        &mut status,
        &crate::app::services::remove_status_service::Options::default(),
        |_| None,
        revocation,
    )
    .await?;

    Ok(Outcome::StatusDeleted(status.id))
}

async fn revoke_quote(
    context: &mut Context<'_>,
    activity: &Activity,
    account: &crate::models::account::AccountRow,
    object_uri: &str,
) -> AppResult<Outcome> {
    let quote = sqlx::query_as::<_, Quote>(sqlx::AssertSqlSafe(format!(
        "SELECT {} FROM quotes \
         WHERE approval_uri = $1 AND quoted_account_id = $2 AND state IN (0, 1) LIMIT 1",
        crate::models::quote::COLUMNS
    )))
    .bind(object_uri)
    .bind(account.id)
    .fetch_optional(context.pool)
    .await?;

    let Some(mut quote) = quote else {
        return Ok(Outcome::Noop);
    };

    let status = StatusRow::find_by_id(context.pool, quote.status_id).await?;
    if status.is_some() {
        forward(context, activity, account, Some(quote.status_id)).await?;
    }

    quote.reject(context.pool).await?;

    if status.is_some() {
        workers::perform_async(
            context.redis,
            workers::distribution(),
            vec![
                serde_json::json!(quote.status_id),
                serde_json::json!({ "update": true }),
            ],
        )
        .await?;
    }

    Ok(Outcome::QuoteRevoked(quote.id))
}

async fn forward(
    context: &mut Context<'_>,
    activity: &Activity,
    account: &crate::models::account::AccountRow,
    status_id: Option<i64>,
) -> AppResult<()> {
    let Some(status_id) = status_id else {
        return Ok(());
    };
    // Upstream builds the forwarder from `forwardable_json` unconditionally here, so an
    // activity without a verified signature or proof is forwarded as a JSON `null` body;
    // forward nothing in that case instead.
    let Some(forwardable_json) = activity.options().forwardable_json.as_ref() else {
        return Ok(());
    };
    crate::app::lib::activitypub::forwarder::forward(
        context.pool,
        context.redis,
        account.id,
        forwardable_json,
        status_id,
    )
    .await?;
    Ok(())
}

async fn find_status(
    context: &Context<'_>,
    account_id: i64,
    uri: &str,
) -> AppResult<Option<StatusRow>> {
    Ok(sqlx::query_as::<_, StatusRow>(sqlx::AssertSqlSafe(format!(
        "SELECT {} FROM statuses WHERE deleted_at IS NULL AND uri = $1 AND account_id = $2 \
         ORDER BY id DESC LIMIT 1",
        crate::models::status::COLUMNS
    )))
    .bind(uri)
    .bind(account_id)
    .fetch_optional(context.pool)
    .await?)
}

async fn feature_authorization_from_object(
    context: &Context<'_>,
    activity: &Activity,
    account: &crate::models::account::AccountRow,
) -> AppResult<Option<CollectionItem>> {
    let approval_uri = match crate::app::helpers::json_ld_helper::value_or_id(activity.object()) {
        Some(Value::String(uri)) => uri,
        _ => return Ok(None),
    };

    Ok(
        sqlx::query_as::<_, CollectionItem>(sqlx::AssertSqlSafe(format!(
            "SELECT {} FROM collection_items \
         INNER JOIN collections ON collections.id = collection_items.collection_id \
         WHERE collections.local = TRUE AND collection_items.approval_uri = $1 \
           AND collection_items.account_id = $2 LIMIT 1",
            crate::models::collection_item::COLUMNS
                .split(", ")
                .map(|column| format!("collection_items.{column}"))
                .collect::<Vec<_>>()
                .join(", ")
        )))
        .bind(&approval_uri)
        .bind(account.id)
        .fetch_optional(context.pool)
        .await?,
    )
}
