use crate::app::lib::request::Signer;
use crate::app::services::activitypub_context::Context;
use crate::app::services::activitypub_fetch_replies_service::{self, Options};
use crate::error::AppResult;
use crate::models::status::StatusRow;

pub async fn perform(
    context: &mut Context<'_>,
    parent_status_id: i64,
    replies_uri: &serde_json::Value,
    options: &Options,
    signer: Option<Signer<'_>>,
) -> AppResult<()> {
    let Some(status) = StatusRow::find_by_id(context.pool, parent_status_id).await? else {
        return Ok(());
    };
    let Some(account) = crate::models::account::find_by_id(context.pool, status.account_id).await?
    else {
        return Ok(());
    };

    activitypub_fetch_replies_service::call(context, &account.uri, replies_uri, options, signer)
        .await?;
    Ok(())
}
