use crate::app::services::activitypub_process_account_service::Context;
use crate::app::services::resolve_account_service::{self, Options};
use crate::error::AppResult;
use crate::models::account;
use crate::models::concerns::attachmentable::Storage;

pub async fn perform(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    account_id: i64,
    now_epoch: i64,
    request_id: Option<&str>,
) -> AppResult<()> {
    let Some(account) = account::find_by_id(context.pool, account_id).await? else {
        return Ok(());
    };

    let mut redis = context.redis.clone();
    if !account
        .needs_background_refresh(context.pool, &mut redis, now_epoch)
        .await?
    {
        return Ok(());
    }

    let _ = resolve_account_service::call(
        context,
        storage,
        account,
        &Options {
            request_id: request_id.map(str::to_owned),
            ..Options::default()
        },
    )
    .await?;
    Ok(())
}
