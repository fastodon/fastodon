use crate::app::lib::request::Signer;
use crate::app::services::activitypub_context::Context;
use crate::app::services::activitypub_process_activity_service::ActorVerifier;
use crate::app::services::activitypub_verify_quote_service::{self, Options};
use crate::error::AppResult;
use crate::models::concerns::attachmentable::Storage;
use crate::models::quote::{Quote, BACKGROUND_REFRESH_INTERVAL_SECONDS};

pub async fn perform<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    quote_id: i64,
    signer: Option<Signer<'_>>,
) -> AppResult<()> {
    let Some(mut quote) = Quote::find(context.pool, quote_id).await? else {
        return Ok(());
    };

    let now = context.now.naive_utc();
    if (now - quote.updated_at).num_seconds() < BACKGROUND_REFRESH_INTERVAL_SECONDS {
        return Ok(());
    }

    quote.touch(context.pool, now).await?;

    let approval_uri = quote.approval_uri.clone();
    activitypub_verify_quote_service::call(
        verifier,
        context,
        storage,
        &mut quote,
        approval_uri.as_deref(),
        &Options::default(),
        signer,
    )
    .await
}
