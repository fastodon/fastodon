use crate::app::services::activitypub_context::Context;
use crate::app::services::suspend_account_service::{self, Payloads};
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
    let pool = context.pool;
    let account = match account::find(pool, account_id).await {
        Ok(account) => account,
        Err(AppError::NotFound) => return Ok(()),
        Err(error) => return Err(error),
    };

    let follows = crate::models::follow::Follow::recent_for_account(pool, account.id).await?;
    let target_ids: Vec<i64> = follows
        .iter()
        .map(|follow| follow.target_account_id)
        .collect();
    let targets = crate::models::account::find_many(pool, &target_ids).await?;
    let mut reject_payloads = std::collections::HashMap::new();
    for (follow, target) in follows.into_iter().zip(targets) {
        reject_payloads.insert(
            follow.id,
            crate::app::serializers::ap_hydrate::relation_payload(
                &renderer.ctx,
                &account,
                &target,
                follow.id,
                follow.uri.clone(),
                crate::app::serializers::ap_serializer::reject_follow,
            ),
        );
    }
    let update = crate::app::serializers::ap_hydrate::update_actor(
        pool,
        context.redis,
        renderer,
        &account,
        local_domain,
    )
    .await?;
    let signed_update = crate::app::serializers::ap_hydrate::sign(
        pool,
        renderer,
        payload_context,
        &update,
        &account,
        true,
        None,
    )
    .await?;
    let reject_follow = |follow: &crate::models::follow::Follow| {
        reject_payloads.get(&follow.id).cloned().unwrap_or_default()
    };
    let signed_update_actor = || signed_update.clone();
    let payloads = Payloads {
        reject_follow: &reject_follow,
        signed_update_actor: &signed_update_actor,
    };

    suspend_account_service::call(context, storage, &account, &payloads, signed_in_since).await
}
