use serde_json::Value;

use crate::app::services::activitypub_context::Context;
use crate::error::AppResult;
use crate::models::collection::Collection;
use crate::models::collection_item::CollectionItem;
use crate::models::concerns::attachmentable::Storage;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Rejected,
    Ignored,
    Accepted(i64),
}

pub async fn call(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    item: &mut CollectionItem,
    approval_uri: Option<&str>,
    request_id: Option<&str>,
) -> AppResult<Result<Outcome, crate::app::helpers::json_ld_helper::FetchError>> {
    let draft = context.signer_for(None).await?;
    let signing =
        draft.map(crate::app::lib::http_signature_draft::HttpSignatureDraft::into_request_signer);
    let signer = signing.as_ref();
    let authorization = match crate::app::helpers::json_ld_helper::fetch_resource(
        approval_uri.unwrap_or_default(),
        false,
        crate::app::helpers::json_ld_helper::RaiseOnError::Temporary,
        context.date,
        context.environment,
        signer,
        crate::app::lib::request::DEFAULT_BODY_LIMIT,
    )
    .await
    {
        Ok(json) => json,
        Err(error) => return Ok(Err(error)),
    };

    let Some(authorization) = authorization else {
        item.reject(context.pool).await?;
        return Ok(Ok(Outcome::Rejected));
    };

    let collection_uri = uri_of(authorization.get("interactingObject"));
    let actor_uri = uri_of(authorization.get("interactionTarget"));

    if crate::app::helpers::json_ld_helper::non_matching_uri_hosts(
        approval_uri.unwrap_or_default(),
        actor_uri.as_deref(),
    )
    .unwrap_or(true)
    {
        return Ok(Ok(Outcome::Ignored));
    }

    let matching_type = crate::app::helpers::json_ld_helper::supported_context(
        Some(&authorization),
        crate::app::lib::activitypub_tag_manager::CONTEXT,
    ) && authorization.get("type").is_some_and(|declared| {
        crate::app::helpers::json_ld_helper::equals_or_includes(
            declared,
            &Value::String("FeatureAuthorization".to_owned()),
        )
    });
    if !matching_type {
        return Ok(Ok(Outcome::Ignored));
    }

    let collection = Collection::find(context.pool, item.collection_id).await?;
    if collection.uri != collection_uri {
        return Ok(Ok(Outcome::Ignored));
    }
    if item.object_uri != actor_uri {
        return Ok(Ok(Outcome::Ignored));
    }

    let Some(object_uri) = item.object_uri.clone() else {
        return Ok(Ok(Outcome::Ignored));
    };

    let mut account_id =
        sqlx::query_scalar::<_, i64>("SELECT id FROM accounts WHERE uri = $1 ORDER BY id LIMIT 1")
            .bind(&object_uri)
            .fetch_optional(context.pool)
            .await?;

    if account_id.is_none() {
        let fetched = Box::pin(
            crate::app::services::activitypub_fetch_remote_account_service::call(
                context,
                storage,
                &object_uri,
                &crate::app::services::activitypub_fetch_remote_account_service::Options {
                    suppress_errors: true,
                    request_id: request_id.map(str::to_owned),
                    ..Default::default()
                },
            ),
        )
        .await?;
        account_id = fetched.ok().flatten().map(|account| account.id);
    }

    let Some(account_id) = account_id else {
        return Ok(Ok(Outcome::Ignored));
    };

    let updated = sqlx::query_as::<_, CollectionItem>(sqlx::AssertSqlSafe(format!(
        "UPDATE collection_items SET account_id = $2, approval_uri = $3, state = $4, \
         updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1 RETURNING {}",
        crate::models::collection_item::COLUMNS
    )))
    .bind(item.id)
    .bind(account_id)
    .bind(approval_uri)
    .bind(crate::models::collection_item::State::Accepted.as_i32())
    .fetch_one(context.pool)
    .await?;
    *item = updated;

    Ok(Ok(Outcome::Accepted(item.id)))
}

fn uri_of(value: Option<&Value>) -> Option<String> {
    match crate::app::helpers::json_ld_helper::value_or_id(value.unwrap_or(&Value::Null)) {
        Some(Value::String(uri)) => Some(uri),
        _ => None,
    }
}
