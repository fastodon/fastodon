use crate::vendor::ruby_string::is_blank;
use serde_json::Value;

use crate::app::lib::request::Signer;
use crate::app::services::activitypub_context::Context;
use crate::app::services::{
    activitypub_fetch_remote_featured_collection_service as fetch_remote_featured_collection_service,
    activitypub_process_featured_collection_service as process_featured_collection_service,
};
use crate::error::AppResult;
use crate::models::account::AccountRow;

pub const MAX_PAGES: usize = 10;

pub const MAX_ITEMS: usize = 50;

pub async fn call(
    context: &mut Context<'_>,
    account: &AccountRow,
    request_id: Option<&str>,
    signer: Option<Signer<'_>>,
) -> AppResult<()> {
    let Some(collections_url) = account.collections_url.clone().filter(|url| !is_blank(url)) else {
        return Ok(());
    };

    if account.decision(false).is_suspended() || account.is_local() {
        return Ok(());
    }

    let draft = match signer {
        None => context.signer_for(None).await?,
        Some(_) => None,
    };
    let signing =
        draft.map(crate::app::lib::http_signature_draft::HttpSignatureDraft::into_request_signer);
    let signer = signer.or(signing.as_ref());

    let fetched = crate::app::helpers::json_ld_helper::collection_items(
        &Value::String(collections_url),
        Some(MAX_PAGES),
        None,
        Some(&account.uri),
        context.date,
        context.environment,
        signer,
    )
    .await?;

    let Some((items, _)) = fetched else {
        return Ok(());
    };

    for item in items.into_iter().take(MAX_ITEMS) {
        match &item {
            Value::String(uri) => {
                fetch_remote_featured_collection_service::call(
                    context, uri, None, None, request_id,
                )
                .await?;
            }
            _ => {
                process_featured_collection_service::call(context, account, &item, request_id)
                    .await?;
            }
        }
    }

    Ok(())
}
