use crate::app::lib::request::Signer;
use crate::app::services::activitypub_context::Context;
use crate::app::services::activitypub_synchronize_followers_service;
use crate::error::AppResult;
use crate::models::account;

pub async fn perform(
    context: &mut Context<'_>,
    account_id: i64,
    url: &str,
    expected_digest: Option<&str>,
    signer: Option<Signer<'_>>,
) -> AppResult<()> {
    let Some(account) = account::find_by_id(context.pool, account_id).await? else {
        return Ok(());
    };

    activitypub_synchronize_followers_service::call(context, &account, url, expected_digest, signer)
        .await
}
