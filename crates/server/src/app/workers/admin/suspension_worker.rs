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

    let payloads = Payloads {
        renderer,
        context: payload_context,
        local_domain,
    };

    suspend_account_service::call(context, storage, &account, &payloads, signed_in_since).await
}
