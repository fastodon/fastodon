use crate::app::services::delete_account_service::{self, Context, Options};
use crate::error::{AppError, AppResult};
use crate::models::account;
use crate::models::concerns::attachmentable::Storage;

pub async fn perform(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    account_id: i64,
) -> AppResult<()> {
    let mut account = match account::find(context.pool, account_id).await {
        Ok(account) => account,
        Err(AppError::NotFound) => return Ok(()),
        Err(error) => return Err(error),
    };

    if !account.decision(false).is_unavailable() {
        return Ok(());
    }

    let options = Options {
        suspended_at: account.suspended_at,
        ..Options::reserving()
    };
    delete_account_service::call(context, storage, &mut account, &options).await
}
