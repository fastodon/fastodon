use crate::app::services::activitypub_fetch_remote_account_service as fetch_remote_account_service;
use crate::app::services::activitypub_fetch_remote_actor_service::Options;
use crate::app::services::activitypub_process_account_service::Context;
use crate::error::AppResult;
use crate::models::account::{self, AccountRow};
use crate::models::concerns::attachmentable::Storage;

pub async fn perform(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    account_id: i64,
) -> AppResult<()> {
    let Some(account) = remote_account(context, account_id).await? else {
        return Ok(());
    };

    let _ =
        fetch_remote_account_service::call(context, storage, &account.uri, &Options::suppressing())
            .await?;
    Ok(())
}

async fn remote_account(context: &Context<'_>, account_id: i64) -> AppResult<Option<AccountRow>> {
    Ok(account::find_by_id(context.pool, account_id)
        .await?
        .filter(|account| account.domain.is_some()))
}
