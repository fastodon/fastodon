use crate::app::services::activitypub_fetch_remote_actor_service as actor_service;
use crate::error::AppResult;
use crate::models::account::AccountRow;
use crate::models::concerns::attachmentable::Storage;

pub use actor_service::{Error, Options};

pub async fn call(
    context: &mut crate::app::services::activitypub_process_account_service::Context<'_>,
    storage: &Storage<'_>,
    uri: &str,
    options: &Options,
) -> AppResult<Result<Option<AccountRow>, Error>> {
    actor_service::call(context, storage, uri, options).await
}
