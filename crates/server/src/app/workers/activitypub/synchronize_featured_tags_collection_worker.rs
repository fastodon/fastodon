use crate::app::lib::request::Signer;
use crate::app::services::activitypub_context::Context;
use crate::app::services::activitypub_fetch_featured_tags_collection_service as fetch_featured_tags_collection_service;
use crate::error::{AppError, AppResult};
use crate::models::account;

pub async fn perform(
    context: &mut Context<'_>,
    account_id: i64,
    url: &str,
    signer: Option<Signer<'_>>,
) -> AppResult<()> {
    let account = match account::find(context.pool, account_id).await {
        Ok(account) => account,
        Err(AppError::NotFound) => return Ok(()),
        Err(error) => return Err(error),
    };

    fetch_featured_tags_collection_service::call(context, &account, url, signer).await
}
