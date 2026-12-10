use serde_json::Value;

use crate::app::services::activitypub_context::Context;
use crate::error::AppResult;
use crate::models::collection::Collection;

pub async fn call(
    context: &mut Context<'_>,
    uri: &str,
    prefetched_body: Option<&str>,
    on_behalf_of: Option<i64>,
    request_id: Option<&str>,
) -> AppResult<Option<Collection>> {
    let json = match prefetched_body {
        Some(body) => crate::app::helpers::json_ld_helper::body_to_json(body, Some(uri)),
        None => {
            let draft = context.signer_for(on_behalf_of).await?;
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
    };

    let Some(json) = json else {
        return Ok(None);
    };

    if !crate::app::helpers::json_ld_helper::supported_context(
        Some(&json),
        crate::app::lib::activitypub_tag_manager::CONTEXT,
    ) {
        return Ok(None);
    }
    if json.get("type").and_then(Value::as_str) != Some("FeaturedCollection") {
        return Ok(None);
    }

    let Some(attributed_to) = json.get("attributedTo").and_then(Value::as_str) else {
        return Ok(None);
    };
    let account_id =
        sqlx::query_scalar::<_, i64>("SELECT id FROM accounts WHERE uri = $1 ORDER BY id LIMIT 1")
            .bind(attributed_to)
            .fetch_optional(context.pool)
            .await?;
    let Some(account_id) = account_id else {
        return Ok(None);
    };
    let account = crate::models::account::find(context.pool, account_id).await?;

    if let Some(existing) =
        Collection::find_by_account_and_uri(context.pool, account.id, uri).await?
    {
        return Ok(Some(existing));
    }

    crate::app::services::activitypub_process_featured_collection_service::call(
        context, &account, &json, request_id,
    )
    .await
}
