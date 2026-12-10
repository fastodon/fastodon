use crate::app::services::activitypub_process_account_service::Context;
use crate::app::services::resolve_account_service::{self, Options};
use crate::error::AppResult;
use crate::models::concerns::attachmentable::Storage;

pub async fn perform(context: &mut Context<'_>, storage: &Storage<'_>, uri: &str) -> AppResult<()> {
    let _ = resolve_account_service::call(context, storage, uri, &Options::default()).await?;
    Ok(())
}
