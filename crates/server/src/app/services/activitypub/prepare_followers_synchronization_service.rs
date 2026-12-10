use serde_json::Value;

use crate::app::services::activitypub_context::Context;
use crate::app::workers;
use crate::error::AppResult;
use crate::models::account::AccountRow;

pub async fn call(
    context: &mut Context<'_>,
    account: &AccountRow,
    params: &Value,
) -> AppResult<()> {
    let collection_id = params.get("collectionId").and_then(Value::as_str);
    if collection_id != Some(account.followers_url.as_str()) {
        return Ok(());
    }

    let url = params.get("url").and_then(Value::as_str);
    if crate::app::helpers::json_ld_helper::non_matching_uri_hosts(&account.uri, url) == Some(true)
    {
        return Ok(());
    }

    let digest = params.get("digest").and_then(Value::as_str);
    let local_hash = account
        .local_followers_hash(context.pool, context.redis, context.uris)
        .await?;
    if digest == Some(local_hash.as_str()) {
        return Ok(());
    }

    workers::perform_async(
        context.redis,
        workers::activitypub_followers_synchronization(),
        vec![
            serde_json::json!(account.id),
            serde_json::json!(url),
            serde_json::json!(digest),
        ],
    )
    .await?;

    Ok(())
}
