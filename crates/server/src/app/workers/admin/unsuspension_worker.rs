use crate::app::services::activitypub_context::Context;
use crate::app::services::suspend_account_service::Payloads;
use crate::app::services::unsuspend_account_service;
use crate::error::{AppError, AppResult};
use crate::models::account;
use crate::models::concerns::attachmentable::Storage;

pub async fn perform(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    account_id: i64,
    renderer: &crate::app::lib::inline_renderer::Renderer,
    payload_context: &crate::app::serializers::ap_hydrate::PayloadContext<'_>,
    local_domain: &str,
    signed_in_since: chrono::NaiveDateTime,
) -> AppResult<()> {
    let account = match account::find(context.pool, account_id).await {
        Ok(account) => account,
        Err(AppError::NotFound) => return Ok(()),
        Err(error) => return Err(error),
    };

    let update = crate::app::serializers::ap_hydrate::update_actor(
        context.pool,
        context.redis,
        renderer,
        &account,
        local_domain,
    )
    .await?;
    let signed_update = crate::app::serializers::ap_hydrate::sign(
        context.pool,
        renderer,
        payload_context,
        &update,
        &account,
        true,
        None,
    )
    .await?;
    let reject_follow = |_: &crate::models::follow::Follow| String::new();
    let signed_update_actor = || signed_update.clone();
    let payloads = Payloads {
        reject_follow: &reject_follow,
        signed_update_actor: &signed_update_actor,
    };

    unsuspend_account_service::call(context, storage, &account, &payloads, signed_in_since).await
}
