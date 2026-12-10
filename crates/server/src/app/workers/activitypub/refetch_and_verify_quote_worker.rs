use crate::app::services::activitypub_context::Context;
use crate::app::services::activitypub_process_activity_service::ActorVerifier;
use crate::app::services::activitypub_verify_quote_service::{self, Options};
use crate::app::workers;
use crate::error::{AppError, AppResult};
use crate::models::concerns::attachmentable::Storage;
use crate::models::quote::Quote;

pub async fn perform<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    quote_id: i64,
    quoted_uri: &str,
    approval_uri: Option<&str>,
    request_id: Option<&str>,
) -> AppResult<()> {
    let Some(mut quote) = Quote::find(context.pool, quote_id).await? else {
        return Ok(());
    };
    let before = quote.state();

    let result = activitypub_verify_quote_service::call(
        verifier,
        context,
        storage,
        &mut quote,
        approval_uri,
        &Options {
            fetchable_quoted_uri: Some(quoted_uri.to_owned()),
            request_id: request_id.map(str::to_owned),
            ..Options::default()
        },
        None,
    )
    .await;

    match result {
        Ok(()) => {}
        Err(AppError::NotFound) => return Ok(()),
        Err(error) => return Err(error),
    }

    if quote.state() != before {
        workers::perform_async(
            context.redis,
            workers::distribution(),
            vec![
                serde_json::Value::from(quote.status_id),
                serde_json::json!({ "update": true }),
            ],
        )
        .await?;
    }

    Ok(())
}
