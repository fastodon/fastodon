use crate::app::services::delete_account_service::Context;
use crate::app::services::purge_domain_service;
use crate::error::AppResult;
use crate::models::concerns::attachmentable::Storage;

pub async fn perform(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    domain: &str,
) -> AppResult<()> {
    purge_domain_service::call(context, storage, domain).await
}
